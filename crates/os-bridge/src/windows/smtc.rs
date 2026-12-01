use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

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
    // Strip .exe or UWP package suffix cleanly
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

fn read_session(session: &GlobalSystemMediaTransportControlsSession) -> Option<OsMediaMetadata> {
    let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props.Title().ok()?.to_string().trim().to_string();
    let artist = props.Artist().ok().map(|s| s.to_string().trim().to_string()).unwrap_or_default();
    let album = props.AlbumTitle().ok().map(|s| s.to_string().trim().to_string()).unwrap_or_default();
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

    Some(OsMediaMetadata {
        track_title: title,
        artist,
        album,
        player_name: friendly_player_name(&aumid),
        is_playing,
    })
}

/// Poll live Windows System Media Transport Controls (SMTC) for instant track/artist/play-state.
/// Prefers the current session if playing, else scans all active sessions for a playing track.
pub fn poll_os_media_metadata() -> Option<OsMediaMetadata> {
    let _mta = MtaGuard::enter()?;
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .get()
        .ok()?;

    let current = mgr.GetCurrentSession().ok().and_then(|s| read_session(&s));
    if let Some(ref cur) = current {
        if cur.is_playing && !cur.track_title.is_empty() {
            return current;
        }
    }

    // If current session is paused/empty, check if another session is actively playing
    if let Ok(sessions) = mgr.GetSessions() {
        let count = sessions.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(sess) = sessions.GetAt(i) {
                if let Some(meta) = read_session(&sess) {
                    if meta.is_playing && !meta.track_title.is_empty() {
                        return Some(meta);
                    }
                }
            }
        }
    }

    current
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
}
