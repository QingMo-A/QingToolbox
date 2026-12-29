//! Advertise the actual mpv session through Windows, the same source Qing Island uses.
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use windows::{
    core::{factory, Result, HSTRING},
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus as Status, MediaPlaybackType as Kind,
        PlaybackPositionChangeRequestedEventArgs as SeekArgs,
        SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as ButtonArgs,
        SystemMediaTransportControlsTimelineProperties as Timeline,
    },
    Win32::{Foundation::HWND, System::WinRT::ISystemMediaTransportControlsInterop},
};

pub struct Transport {
    controls: Controls,
    buttons: i64,
    seek: i64,
    published: bool,
    last: Option<(Instant, bool, bool, f64, f64, f64)>,
}

fn send(app: &AppHandle, action: &str, position: f64) {
    let _ = app.emit_to(
        "main",
        "media-command",
        serde_json::json!({ "action":action, "position":position }),
    );
}

fn span(seconds: f64) -> TimeSpan {
    TimeSpan {
        Duration: (seconds.max(0.) * 10_000_000.) as i64,
    }
}

impl Transport {
    pub fn new(hwnd: HWND, app: &AppHandle) -> Result<Self> {
        let interop = factory::<Controls, ISystemMediaTransportControlsInterop>()?;
        let controls: Controls = unsafe { interop.GetForWindow(hwnd)? };
        controls.SetIsEnabled(false)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        let target = app.clone();
        let buttons = controls.ButtonPressed(&TypedEventHandler::<Controls, ButtonArgs>::new(
            move |_, args| {
                let action = match args.ok()?.Button()? {
                    Button::Play => "play",
                    Button::Pause => "pause",
                    Button::Next => "next",
                    Button::Previous => "previous",
                    _ => return Ok(()),
                };
                send(&target, action, 0.);
                Ok(())
            },
        ))?;
        let target = app.clone();
        let seek = controls
            .PlaybackPositionChangeRequested(&TypedEventHandler::<Controls, SeekArgs>::new(
                move |_, args| {
                    send(
                        &target,
                        "seek",
                        args.ok()?.RequestedPlaybackPosition()?.Duration as f64 / 1e7,
                    );
                    Ok(())
                },
            ))
            .inspect_err(|_| {
                let _ = controls.RemoveButtonPressed(buttons);
            })?;
        Ok(Self {
            controls,
            buttons,
            seek,
            published: false,
            last: None,
        })
    }

    pub fn clear(&mut self) {
        if self.published {
            let _ = self.controls.SetPlaybackStatus(Status::Closed);
            let _ = self.controls.SetIsEnabled(false);
            let _ = self.controls.DisplayUpdater().and_then(|u| u.ClearAll());
        }
        self.published = false;
        self.last = None;
    }

    pub fn publish(&mut self, video: bool, title: &str, artist: &str) -> Result<()> {
        let display = self.controls.DisplayUpdater()?;
        display.ClearAll()?;
        if video {
            display.SetType(Kind::Video)?;
            display.VideoProperties()?.SetTitle(&HSTRING::from(title))?;
        } else {
            display.SetType(Kind::Music)?;
            let music = display.MusicProperties()?;
            music.SetTitle(&HSTRING::from(title))?;
            music.SetArtist(&HSTRING::from(artist))?;
        }
        display.Update()?;
        self.controls.SetIsEnabled(true)?;
        self.published = true;
        self.last = None;
        Ok(())
    }

    pub fn update(
        &mut self,
        paused: bool,
        skip: bool,
        time: f64,
        duration: f64,
        rate: f64,
    ) -> Result<()> {
        let now = Instant::now();
        if let Some((at, was_paused, could_skip, pos, len, speed)) = self.last {
            let age = now.duration_since(at).as_secs_f64();
            let expected = pos + if was_paused { 0. } else { age * speed };
            if (paused, skip, duration, rate) == (was_paused, could_skip, len, speed)
                && (time - expected).abs() < 0.2
                && (paused || age < 3.)
            {
                return Ok(());
            }
        }
        if self.last.is_none_or(|(_, _, old, ..)| old != skip) {
            self.controls.SetIsNextEnabled(skip)?;
            self.controls.SetIsPreviousEnabled(skip)?;
        }
        if self.last.is_none_or(|(_, _, _, _, _, old)| old != rate) {
            self.controls.SetPlaybackRate(rate)?;
        }
        let line = Timeline::new()?;
        line.SetStartTime(span(0.))?;
        line.SetMinSeekTime(span(0.))?;
        line.SetEndTime(span(duration))?;
        line.SetMaxSeekTime(span(duration))?;
        line.SetPosition(span(time.min(duration)))?;
        self.controls.UpdateTimelineProperties(&line)?;
        if self.last.is_none_or(|(_, old, ..)| old != paused) {
            self.controls.SetPlaybackStatus(if paused {
                Status::Paused
            } else {
                Status::Playing
            })?;
        }
        self.last = Some((now, paused, skip, time, duration, rate));
        Ok(())
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.clear();
        let _ = self.controls.RemoveButtonPressed(self.buttons);
        let _ = self
            .controls
            .RemovePlaybackPositionChangeRequested(self.seek);
    }
}
