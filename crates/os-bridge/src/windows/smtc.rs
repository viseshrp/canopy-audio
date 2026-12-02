use std::sync::{Mutex, OnceLock};

use mdr_core::PlaybackOperation;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::wasapi_guard::{self, RenderAudioSnapshot};
use crate::{OsMediaMetadata, OsMediaPollResult};

struct MtaGuard {
    should_uninit: bool,
}

impl MtaGuard {
    fn enter() -> Option<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_ok() {
                Some(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Some(Self {
                    should_uninit: false,
                })
            } else {
                None
            }
        }
    }
}

impl Drop for MtaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

fn last_local_aumid_slot() -> &'static Mutex<Option<String>> {
    static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn friendly_player_name(aumid: &str) -> String {
    let lower = aumid.to_lowercase();
    if lower.contains("cinhimbnkkghhklpknlkffjgod")
        || lower.contains("youtubemusic")
        || (lower.contains("youtube") && lower.contains("music"))
    {
        return "YouTube Music".to_string();
    }
    if lower.contains("spotify") {
        return "Spotify".to_string();
    }
    if lower.contains("applemusic") || lower.contains("itunes") {
        return "Apple Music".to_string();
    }
    if lower.contains("tidal") {
        return "TIDAL".to_string();
    }
    if lower.contains("vlc") {
        return "VLC".to_string();
    }
    if lower.contains("chrome") {
        return "Chrome".to_string();
    }
    if lower.contains("msedge") || lower.contains("edge") {
        return "Microsoft Edge".to_string();
    }
    if lower.contains("firefox")
        || lower.contains("308046b0af4a39cb")
        || lower.contains("e7cf176e110c211b")
    {
        return "Firefox".to_string();
    }
    if lower.contains("mullvad") {
        return "Mullvad Browser".to_string();
    }
    if lower.contains("brave") {
        return "Brave".to_string();
    }
    if lower.contains("foobar") {
        return "foobar2000".to_string();
    }
    let base = aumid
        .rsplit(['\\', '/', '!'])
        .next()
        .unwrap_or(aumid)
        .trim_end_matches(".exe")
        .trim();
    if base.is_empty() {
        "Desktop Media".to_string()
    } else {
        base.to_string()
    }
}

fn is_spotify_aumid(aumid: &str) -> bool {
    aumid.to_lowercase().contains("spotify")
}

/// Match an SMTC SourceAppUserModelId (e.g. `Chrome._crx_...`, `Spotify.exe`,
/// `SpotifyAB.SpotifyMusic_...!Spotify`) against a lowercased WASAPI process name (`chrome.exe`).
fn aumid_matches_process(aumid: &str, proc_name_lower: &str) -> bool {
    let a = aumid.to_lowercase();
    let stem = proc_name_lower.trim_end_matches(".exe");
    if stem.is_empty() {
        return false;
    }
    if a.contains(stem) {
        return true;
    }
    // Common browser/PWA/UWP/desktop media app aliases
    match stem {
        "chrome" => a.contains("cinhimbnkkghhklpknlkffjgod") || a.contains("google.chrome"),
        "msedge" => a.contains("edge"),
        "firefox" => {
            a.contains("firefox")
                || a.contains("308046b0af4a39cb")
                || a.contains("e7cf176e110c211b")
        }
        "mullvadbrowser" => a.contains("mullvad"),
        "spotify" | "spotifylauncher" => a.contains("spotify"),
        "applemusic" | "itunes" => a.contains("applemusic") || a.contains("itunes"),
        "youtube music" | "youtube-music" => a.contains("youtube") && a.contains("music"),
        _ => false,
    }
}

fn best_matching_peak(aumid: &str, peaks: &std::collections::HashMap<String, f32>) -> f32 {
    peaks
        .iter()
        .filter(|(p, _)| aumid_matches_process(aumid, p))
        .map(|(_, &v)| v)
        .fold(0.0f32, f32::max)
}

#[derive(Debug, Clone)]
struct SmtcCandidate {
    meta: OsMediaMetadata,
    aumid: String,
    is_current: bool,
}

/// Select the best local SMTC session index and its tier (`>= 4` means verified active in WASAPI).
/// Remote-only sessions (e.g. Spotify Connect playing on another device with no active WASAPI
/// render stream on this PC) are filtered out so they can never hijack local Now Playing.
fn select_best_candidate_index(
    candidates: &[SmtcCandidate],
    audio: &RenderAudioSnapshot,
    last_local_aumid: Option<&str>,
) -> Option<(usize, u8)> {
    let any_candidate_active_in_wasapi = candidates.iter().any(|c| {
        audio
            .any_active
            .iter()
            .any(|p| aumid_matches_process(&c.aumid, p))
            || audio
                .any_audible
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p))
    });

    candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, c)| {
            let is_headset_audible = audio
                .headset_audible
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p));
            let is_any_audible = audio
                .any_audible
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p));
            let is_headset_active = audio
                .headset_active
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p));
            let is_any_active = audio
                .any_active
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p));
            let is_known_local = audio
                .known_local
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p));
            let is_last_local = last_local_aumid
                .map(|last| last.eq_ignore_ascii_case(&c.aumid))
                .unwrap_or(false);
            let peak_milli = (best_matching_peak(&c.aumid, &audio.peaks) * 1000.0).round() as u32;

            // Detect remote-only playback (e.g. Spotify Connect playing on a phone/speaker):
            // SMTC reports Playing, yet the process has NO active/audible WASAPI render session
            // on this PC.
            let is_remote_only_playing = c.meta.is_playing
                && !is_any_audible
                && !is_any_active
                && (is_spotify_aumid(&c.aumid)
                    || audio.any_active.is_empty()
                    || any_candidate_active_in_wasapi);

            if is_remote_only_playing {
                return None;
            }

            let tier: u8 = if c.meta.is_playing && is_headset_audible {
                7
            } else if c.meta.is_playing && is_any_audible {
                6
            } else if c.meta.is_playing && is_headset_active {
                5
            } else if c.meta.is_playing && is_any_active {
                4
            } else if c.meta.is_playing {
                // Fallback for unrecognized non-Spotify local player when PC has unmatched active audio
                3
            } else {
                // Local paused / stopped session
                2
            };

            let score: (u8, u8, u8, u8, u32) = if tier >= 4 {
                (
                    tier,
                    u8::from(peak_milli > 0),
                    u8::from(c.is_current),
                    u8::from(is_last_local),
                    peak_milli,
                )
            } else {
                (
                    tier,
                    u8::from(is_last_local),
                    u8::from(is_known_local),
                    u8::from(c.is_current),
                    peak_milli,
                )
            };

            Some((idx, tier, score))
        })
        .max_by_key(|(_, _, score)| *score)
        .map(|(idx, tier, _)| (idx, tier))
}

fn read_session(
    session: &GlobalSystemMediaTransportControlsSession,
) -> Option<(OsMediaMetadata, String)> {
    let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props.Title().ok()?.to_string().trim().to_string();
    let artist = props
        .Artist()
        .ok()
        .map(|s| s.to_string().trim().to_string())
        .unwrap_or_default();
    let album = props
        .AlbumTitle()
        .ok()
        .map(|s| s.to_string().trim().to_string())
        .unwrap_or_default();
    let aumid = session
        .SourceAppUserModelId()
        .ok()
        .map(|s| s.to_string())
        .unwrap_or_default();

    let is_playing = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|info| info.PlaybackStatus().ok())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    if title.is_empty() && artist.is_empty() {
        return None;
    }

    Some((
        OsMediaMetadata {
            track_title: title,
            artist,
            album,
            player_name: friendly_player_name(&aumid),
            is_playing,
        },
        aumid,
    ))
}

enum CollectResult {
    Local(OsMediaMetadata, GlobalSystemMediaTransportControlsSession),
    RemoteOnlySuppressed,
    None,
}

fn collect_best_session(device_name_hint: Option<&str>) -> CollectResult {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return CollectResult::None;
    };
    let Ok(mgr) = op.get() else {
        return CollectResult::None;
    };

    let current_aumid = mgr
        .GetCurrentSession()
        .ok()
        .and_then(|s| s.SourceAppUserModelId().ok())
        .map(|s| s.to_string());

    let mut candidates = Vec::new();
    let mut raw_sessions = Vec::new();
    if let Ok(sessions) = mgr.GetSessions() {
        let count = sessions.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(sess) = sessions.GetAt(i) {
                if let Some((meta, aumid)) = read_session(&sess) {
                    let is_current = current_aumid
                        .as_deref()
                        .map(|cur| cur.eq_ignore_ascii_case(&aumid))
                        .unwrap_or(false);
                    candidates.push(SmtcCandidate {
                        meta,
                        aumid,
                        is_current,
                    });
                    raw_sessions.push(sess);
                }
            }
        }
    }

    if candidates.is_empty() {
        return CollectResult::None;
    }

    let playing_count = candidates.iter().filter(|c| c.meta.is_playing).count();
    let audio = wasapi_guard::poll_render_audio_snapshot(device_name_hint, playing_count > 1);
    let last_local = last_local_aumid_slot()
        .lock()
        .ok()
        .and_then(|g| g.clone());

    let Some((best_idx, tier)) =
        select_best_candidate_index(&candidates, &audio, last_local.as_deref())
    else {
        return CollectResult::RemoteOnlySuppressed;
    };

    if tier >= 4 {
        if let Ok(mut slot) = last_local_aumid_slot().lock() {
            *slot = Some(candidates[best_idx].aumid.clone());
        }
    }

    let meta = candidates[best_idx].meta.clone();
    let sess = raw_sessions.swap_remove(best_idx);
    CollectResult::Local(meta, sess)
}

/// Poll live Windows System Media Transport Controls (SMTC) for instant track/artist/play-state.
/// Always cross-checks live WASAPI render endpoints so a player actually outputting audio on this
/// PC (especially to the connected headset) always beats remote-only sessions (e.g. Spotify Connect
/// playing on another device), even when the local player is paused or between tracks.
pub fn poll_os_media_metadata(device_name_hint: Option<&str>) -> OsMediaPollResult {
    let Some(_mta) = MtaGuard::enter() else {
        return OsMediaPollResult::None;
    };
    match collect_best_session(device_name_hint) {
        CollectResult::Local(meta, _) => OsMediaPollResult::Local(meta),
        CollectResult::RemoteOnlySuppressed => OsMediaPollResult::RemoteOnlySuppressed,
        CollectResult::None => OsMediaPollResult::None,
    }
}

/// Send Play / Pause / Next / Previous directly to the winning local Windows SMTC session so
/// controls target the exact local player shown in Now Playing (never hijacked by remote Spotify).
pub fn send_os_media_control(op: PlaybackOperation, device_name_hint: Option<&str>) -> bool {
    let Some(_mta) = MtaGuard::enter() else {
        return false;
    };
    let CollectResult::Local(_, sess) = collect_best_session(device_name_hint) else {
        return false;
    };
    let res = match op {
        PlaybackOperation::Play => {
            let direct = sess
                .TryPlayAsync()
                .ok()
                .and_then(|a| a.get().ok())
                .unwrap_or(false);
            if direct {
                Some(true)
            } else {
                sess.TryTogglePlayPauseAsync().ok().and_then(|a| a.get().ok())
            }
        }
        PlaybackOperation::Pause => {
            let direct = sess
                .TryPauseAsync()
                .ok()
                .and_then(|a| a.get().ok())
                .unwrap_or(false);
            if direct {
                Some(true)
            } else {
                sess.TryTogglePlayPauseAsync().ok().and_then(|a| a.get().ok())
            }
        }
        PlaybackOperation::Next => sess.TrySkipNextAsync().ok().and_then(|a| a.get().ok()),
        PlaybackOperation::Previous => sess.TrySkipPreviousAsync().ok().and_then(|a| a.get().ok()),
    };
    res.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ytm_candidate(is_playing: bool, is_current: bool) -> SmtcCandidate {
        SmtcCandidate {
            meta: OsMediaMetadata {
                track_title: "Local Desktop Track".into(),
                artist: "Local Artist".into(),
                album: String::new(),
                player_name: "YouTube Music".into(),
                is_playing,
            },
            aumid: "Chrome._crx_cinhimbnkkghhklpknlkffjgod".into(),
            is_current,
        }
    }

    fn spotify_candidate(is_playing: bool, is_current: bool) -> SmtcCandidate {
        SmtcCandidate {
            meta: OsMediaMetadata {
                track_title: "Remote Phone Track".into(),
                artist: "Remote Artist".into(),
                album: String::new(),
                player_name: "Spotify".into(),
                is_playing,
            },
            aumid: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
            is_current,
        }
    }

    #[test]
    fn test_friendly_player_names_and_live_smtc_smoke() {
        assert_eq!(
            friendly_player_name("Chrome._crx_cinhimbnkkghhklpknlkffjgod"),
            "YouTube Music"
        );
        assert_eq!(
            friendly_player_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            "Spotify"
        );
        let meta = poll_os_media_metadata(None);
        println!("LIVE_RUST_SMTC: {:?}", meta);
    }

    #[test]
    fn test_local_audible_ytm_beats_remote_spotify_connect() {
        let candidates = vec![spotify_candidate(true, true), ytm_candidate(true, false)];
        let mut audio = RenderAudioSnapshot::default();
        audio.headset_audible.insert("chrome.exe".into());
        audio.any_audible.insert("chrome.exe".into());
        audio.headset_active.insert("chrome.exe".into());
        audio.any_active.insert("chrome.exe".into());
        audio.known_local.insert("chrome.exe".into());
        audio.peaks.insert("chrome.exe".into(), 0.35);

        let (idx, tier) = select_best_candidate_index(&candidates, &audio, None).unwrap();
        assert_eq!(idx, 1);
        assert_eq!(tier, 7);
    }

    #[test]
    fn test_paused_local_ytm_beats_remote_spotify_connect() {
        // Critical regression test: when YTM pauses or switches tracks while Spotify Connect
        // is playing on another device, Spotify has zero active WASAPI session and must NOT take over.
        let candidates = vec![spotify_candidate(true, true), ytm_candidate(false, false)];
        let mut audio = RenderAudioSnapshot::default();
        audio.known_local.insert("chrome.exe".into());

        let (idx, tier) = select_best_candidate_index(
            &candidates,
            &audio,
            Some("Chrome._crx_cinhimbnkkghhklpknlkffjgod"),
        )
        .unwrap();
        assert_eq!(idx, 1);
        assert_eq!(tier, 2);
        assert_eq!(candidates[idx].meta.player_name, "YouTube Music");
    }

    #[test]
    fn test_only_remote_spotify_connect_is_filtered_out() {
        // When ONLY Spotify is open and playing remotely on another device (no local WASAPI),
        // SMTC must NOT claim Spotify is playing on this PC.
        let candidates = vec![spotify_candidate(true, true)];
        let audio = RenderAudioSnapshot::default();
        assert!(select_best_candidate_index(&candidates, &audio, None).is_none());
    }

    #[test]
    fn test_local_spotify_wins_when_actually_playing_on_headset() {
        let candidates = vec![spotify_candidate(true, true), ytm_candidate(false, false)];
        let mut audio = RenderAudioSnapshot::default();
        audio.headset_audible.insert("spotify.exe".into());
        audio.any_audible.insert("spotify.exe".into());
        audio.headset_active.insert("spotify.exe".into());
        audio.any_active.insert("spotify.exe".into());
        audio.known_local.insert("spotify.exe".into());
        audio.known_local.insert("chrome.exe".into());
        audio.peaks.insert("spotify.exe".into(), 0.42);

        let (idx, tier) = select_best_candidate_index(
            &candidates,
            &audio,
            Some("Chrome._crx_cinhimbnkkghhklpknlkffjgod"),
        )
        .unwrap();
        assert_eq!(idx, 0);
        assert_eq!(tier, 7);
    }

    #[test]
    fn test_podcast_silence_with_active_chrome_beats_remote_spotify() {
        // Even if instantaneous peak is 0.0 during a spoken-word pause, active chrome.exe
        // still beats remote-only Spotify Connect.
        let candidates = vec![spotify_candidate(true, true), ytm_candidate(true, false)];
        let mut audio = RenderAudioSnapshot::default();
        audio.headset_active.insert("chrome.exe".into());
        audio.any_active.insert("chrome.exe".into());
        audio.known_local.insert("chrome.exe".into());

        let (idx, tier) = select_best_candidate_index(&candidates, &audio, None).unwrap();
        assert_eq!(idx, 1);
        assert_eq!(tier, 5);
    }
}
