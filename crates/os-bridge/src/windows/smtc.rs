use std::collections::HashSet;

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::wasapi_guard;
use crate::OsMediaMetadata;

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

fn friendly_player_name(aumid: &str) -> String {
    let lower = aumid.to_lowercase();
    if lower.contains("cinhimbnkkghhklpknlkffjgod") || lower.contains("youtubemusic") {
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
    if lower.contains("firefox") {
        return "Firefox".to_string();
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
    // Common browser/PWA/UWP aliases
    match stem {
        "chrome" => a.contains("cinhimbnkkghhklpknlkffjgod") || a.contains("google.chrome"),
        "msedge" => a.contains("edge"),
        "applemusic" | "itunes" => a.contains("applemusic") || a.contains("itunes"),
        _ => false,
    }
}

#[derive(Debug, Clone)]
struct SmtcCandidate {
    meta: OsMediaMetadata,
    aumid: String,
    is_current: bool,
}

fn select_best_session(
    candidates: Vec<SmtcCandidate>,
    audible_procs: &HashSet<String>,
    active_procs: &HashSet<String>,
) -> Option<OsMediaMetadata> {
    candidates
        .into_iter()
        .max_by_key(|c| {
            let is_audible = audible_procs
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p));
            let is_active = active_procs
                .iter()
                .any(|p| aumid_matches_process(&c.aumid, p));

            let tier: u8 = if c.meta.is_playing && is_audible {
                4
            } else if c.meta.is_playing && is_active {
                3
            } else if c.meta.is_playing {
                2
            } else if c.is_current {
                1
            } else {
                0
            };
            (tier, u8::from(c.is_current))
        })
        .map(|c| c.meta)
}

fn read_session(session: &GlobalSystemMediaTransportControlsSession) -> Option<(OsMediaMetadata, String)> {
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

/// Poll live Windows System Media Transport Controls (SMTC) for instant track/artist/play-state.
/// Cross-checks active WASAPI render streams so a player actually outputting audio on this PC
/// (e.g. YouTube Music in Chrome) always beats a remote-only session (e.g. Spotify Connect
/// playing on another device).
pub fn poll_os_media_metadata() -> Option<OsMediaMetadata> {
    let _mta = MtaGuard::enter()?;
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .get()
        .ok()?;

    let current_aumid = mgr
        .GetCurrentSession()
        .ok()
        .and_then(|s| s.SourceAppUserModelId().ok())
        .map(|s| s.to_string());

    let mut candidates = Vec::new();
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
                }
            }
        }
    }

    if candidates.is_empty() {
        return mgr
            .GetCurrentSession()
            .ok()
            .and_then(|s| read_session(&s).map(|(m, _)| m));
    }

    let playing_count = candidates.iter().filter(|c| c.meta.is_playing).count();
    let (audible_procs, active_procs) = if playing_count > 1 {
        wasapi_guard::active_render_audio_processes()
    } else {
        (HashSet::new(), HashSet::new())
    };

    select_best_session(candidates, &audible_procs, &active_procs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_friendly_player_names_and_live_smtc_smoke() {
        assert_eq!(
            friendly_player_name("Chrome._crx_cinhimbnkkghhklpknlkffjgod"),
            "YouTube Music"
        );
        assert_eq!(friendly_player_name("Spotify.exe"), "Spotify");
        let meta = poll_os_media_metadata();
        println!("LIVE_RUST_SMTC: {:?}", meta);
    }

    #[test]
    fn test_local_audible_ytm_beats_remote_spotify_connect() {
        let candidates = vec![
            SmtcCandidate {
                meta: OsMediaMetadata {
                    track_title: "Remote Phone Track".into(),
                    artist: "Remote Artist".into(),
                    album: String::new(),
                    player_name: "Spotify".into(),
                    is_playing: true,
                },
                aumid: "Spotify.exe".into(),
                is_current: true,
            },
            SmtcCandidate {
                meta: OsMediaMetadata {
                    track_title: "Local Desktop Track".into(),
                    artist: "Local Artist".into(),
                    album: String::new(),
                    player_name: "YouTube Music".into(),
                    is_playing: true,
                },
                aumid: "Chrome._crx_cinhimbnkkghhklpknlkffjgod".into(),
                is_current: false,
            },
        ];

        let mut audible = HashSet::new();
        audible.insert("chrome.exe".to_string());
        let mut active = HashSet::new();
        active.insert("chrome.exe".to_string());

        let picked = select_best_session(candidates, &audible, &active).unwrap();
        assert_eq!(picked.player_name, "YouTube Music");
        assert_eq!(picked.track_title, "Local Desktop Track");
    }
}
