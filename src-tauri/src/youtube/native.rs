//! The light engine: Windows' own media player (`Windows.Media.Playback`)
//! plays the audio stream yt-dlp found. It streams over HTTP, seeks with
//! range requests and decodes AAC in the system codec, so the dock links
//! no decoder at all. It also reports to the system media controls: the
//! media keys, Windows' volume flyout and the dock's "Now playing" widget
//! all see it like any other player.

use super::{EngineEvent, Meta, Msg, Snapshot};
use std::sync::mpsc::Sender;

#[cfg(windows)]
pub use imp::Player;

#[cfg(not(windows))]
pub use fallback::Player;

#[cfg(not(windows))]
mod fallback {
    use super::*;

    pub struct Player;

    impl Player {
        pub fn new(_tx: Sender<Msg>) -> Result<Self, String> {
            Err("YouTube audio needs Windows".into())
        }
        pub fn load(&mut self, _stream: &str, _meta: &Meta, _start_ms: u64, _play: bool) -> Result<(), String> {
            Err("YouTube audio needs Windows".into())
        }
        pub fn opened(&mut self) {}
        pub fn play(&self) {}
        pub fn pause(&self) {}
        pub fn seek(&self, _ms: u64) {}
        pub fn set_rate(&mut self, _rate: f64) {}
        pub fn snapshot(&self) -> Snapshot {
            Snapshot::default()
        }
        pub fn set_next(&self, _on: bool) {}
        pub fn stop(&mut self) {}
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::core::HSTRING;
    use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
    use windows::Media::Core::MediaSource;
    use windows::Media::MediaPlaybackType;
    use windows::Media::Playback::{IMediaPlaybackSource, MediaCommandEnablingRule, MediaPlaybackItem, MediaPlaybackState, MediaPlayer, MediaPlayerAudioCategory};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::RandomAccessStreamReference;

    pub struct Player {
        player: MediaPlayer,
        /// Where to start once the stream has opened, and whether to play.
        pending: Option<(u64, bool)>,
        rate: f64,
    }

    const fn span(ms: u64) -> TimeSpan {
        TimeSpan { Duration: ms as i64 * 10_000 }
    }

    impl Player {
        pub fn new(tx: Sender<Msg>) -> Result<Self, String> {
            let player = MediaPlayer::new().map_err(|e| e.message())?;
            let _ = player.SetAudioCategory(MediaPlayerAudioCategory::Media);
            let _ = player.SetAutoPlay(false);
            let ev = |e: EngineEvent| {
                let tx = tx.clone();
                move || {
                    let _ = tx.send(Msg::Engine(e.clone()));
                }
            };
            let opened = ev(EngineEvent::Opened);
            player
                .MediaOpened(&TypedEventHandler::new(move |_, _| {
                    opened();
                    Ok(())
                }))
                .map_err(|e| e.message())?;
            let ended = ev(EngineEvent::Ended);
            player
                .MediaEnded(&TypedEventHandler::new(move |_, _| {
                    ended();
                    Ok(())
                }))
                .map_err(|e| e.message())?;
            let failed_tx = tx.clone();
            player
                .MediaFailed(&TypedEventHandler::new(move |_, args: windows::core::Ref<windows::Media::Playback::MediaPlayerFailedEventArgs>| {
                    let msg = args
                        .as_ref()
                        .map(|a| {
                            let text = a.ErrorMessage().map(|s| s.to_string()).unwrap_or_default();
                            let code = a.ExtendedErrorCode().map(|c| format!("{:#010x}", c.0)).unwrap_or_default();
                            format!("{text} {code}").trim().to_string()
                        })
                        .unwrap_or_default();
                    let _ = failed_tx.send(Msg::Engine(EngineEvent::Failed(msg)));
                    Ok(())
                }))
                .map_err(|e| e.message())?;
            // The media keys' "next" plays what is queued.
            if let Ok(cm) = player.CommandManager() {
                let next_tx = tx.clone();
                let _ = cm.NextReceived(&TypedEventHandler::new(move |_, args: windows::core::Ref<windows::Media::Playback::MediaPlaybackCommandManagerNextReceivedEventArgs>| {
                    if let Some(a) = args.as_ref() {
                        let _ = a.SetHandled(true);
                    }
                    let _ = next_tx.send(Msg::Control("next".into()));
                    Ok(())
                }));
                if let Ok(b) = cm.NextBehavior() {
                    let _ = b.SetEnablingRule(MediaCommandEnablingRule::Never);
                }
            }
            let changed = ev(EngineEvent::Changed);
            player
                .PlaybackSession()
                .and_then(|s| {
                    s.PlaybackStateChanged(&TypedEventHandler::new(move |_, _| {
                        changed();
                        Ok(())
                    }))
                })
                .map_err(|e| e.message())?;
            Ok(Self { player, pending: None, rate: 1.0 })
        }

        /// Opens `stream`; playback starts at `start_ms` once it is open.
        pub fn load(&mut self, stream: &str, meta: &Meta, start_ms: u64, play: bool) -> Result<(), String> {
            // A web address, or a file yt-dlp downloaded (the last resort).
            let source = if stream.starts_with("http") {
                let uri = Uri::CreateUri(&HSTRING::from(stream)).map_err(|e| e.message())?;
                MediaSource::CreateFromUri(&uri).map_err(|e| e.message())?
            } else {
                let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(stream)).and_then(|op| op.join()).map_err(|e| e.message())?;
                MediaSource::CreateFromStorageFile(&file).map_err(|e| e.message())?
            };
            let item = MediaPlaybackItem::Create(&source).map_err(|e| e.message())?;
            // What the media keys' flyout and the "Now playing" widget show.
            if let Ok(props) = item.GetDisplayProperties() {
                let _ = props.SetType(MediaPlaybackType::Music);
                if let Ok(music) = props.MusicProperties() {
                    let _ = music.SetTitle(&HSTRING::from(meta.title.as_str()));
                    let _ = music.SetArtist(&HSTRING::from(meta.channel.as_str()));
                    let _ = music.SetAlbumTitle(&HSTRING::from("YouTube"));
                }
                if !meta.thumbnail.is_empty() {
                    if let Ok(thumb) = Uri::CreateUri(&HSTRING::from(meta.thumbnail.as_str())).and_then(|u| RandomAccessStreamReference::CreateFromUri(&u)) {
                        let _ = props.SetThumbnail(&thumb);
                    }
                }
                let _ = item.ApplyDisplayProperties(&props);
            }
            self.pending = Some((start_ms, play));
            self.player.SetSource(&item).map_err(|e| e.message())?;
            Ok(())
        }

        /// The stream is open: jump to the saved place and start.
        pub fn opened(&mut self) {
            if let Some((start, play)) = self.pending.take() {
                if let Ok(s) = self.player.PlaybackSession() {
                    if start > 0 {
                        let _ = s.SetPosition(span(start));
                    }
                    let _ = s.SetPlaybackRate(self.rate);
                }
                if play {
                    let _ = self.player.Play();
                }
            }
        }

        pub fn play(&self) {
            let _ = self.player.Play();
        }

        pub fn pause(&self) {
            let _ = self.player.Pause();
        }

        pub fn seek(&self, ms: u64) {
            if let Ok(s) = self.player.PlaybackSession() {
                let _ = s.SetPosition(span(ms));
            }
        }

        pub fn set_rate(&mut self, rate: f64) {
            self.rate = rate;
            if let Ok(s) = self.player.PlaybackSession() {
                let _ = s.SetPlaybackRate(rate);
            }
        }

        pub fn snapshot(&self) -> Snapshot {
            let Ok(s) = self.player.PlaybackSession() else { return Snapshot::default() };
            let state = s.PlaybackState().unwrap_or(MediaPlaybackState::None);
            let ms = |t: windows::core::Result<TimeSpan>| t.map(|t| (t.Duration.max(0) / 10_000) as u64).unwrap_or(0);
            Snapshot {
                playing: state == MediaPlaybackState::Playing,
                buffering: state == MediaPlaybackState::Buffering || state == MediaPlaybackState::Opening,
                position_ms: ms(s.Position()),
                duration_ms: ms(s.NaturalDuration()),
            }
        }

        /// Turns the media keys' "next" on while something is queued.
        pub fn set_next(&self, on: bool) {
            if let Ok(b) = self.player.CommandManager().and_then(|cm| cm.NextBehavior()) {
                let _ = b.SetEnablingRule(if on { MediaCommandEnablingRule::Always } else { MediaCommandEnablingRule::Never });
            }
        }

        /// Lets go of the stream; the media keys forget the session.
        pub fn stop(&mut self) {
            self.pending = None;
            let _ = self.player.Pause();
            let _ = self.player.SetSource(None::<&IMediaPlaybackSource>);
        }
    }
}
