//! An entirely local output route. This module never authenticates or starts remote play.
use std::{sync::{Arc, atomic::Ordering}, time::{Duration, Instant}};
use crate::{mapper::PadFrame, stream::{Phase, Repaint, Shared}, vigem::{VirtualPad, report}};

pub(crate) fn run(shared: Arc<Shared>, repaint: Repaint) {
    if !crate::i18n::is_en() { if let Err(e)=crate::desktop_cn::ensure_dll(){shared.fail(e);repaint();return;} }
    let Some(pad) = VirtualPad::new() else {
        shared.fail(if crate::i18n::is_en(){crate::i18n::t("无法创建虚拟手柄。请检查 ViGEmBus 驱动及程序目录中的 ViGEmClient.dll。").into()}else{crate::desktop_cn::dependency_error()});
        repaint();
        return;
    };
    let result = send_frames(&shared, &repaint, |frame| pad.try_update(report(frame)));
    // Release every button even when output fails or the UI has gone away.
    pad.update(report(&PadFrame::default()));
    if let Err(error) = result {
        shared.fail(crate::i18n::format_bilingual!("虚拟手柄输出失败：0x{error:08X}", "Virtual controller output failed: 0x{error:08X}"));
    }
    shared.set(Phase::Ended, "Local controller stopped");
    repaint();
}

fn send_frames(shared: &Shared, repaint: &Repaint,
    mut output: impl FnMut(&PadFrame) -> Result<(), u32>) -> Result<(), u32>
{
    #[cfg(windows)]
    let _resolution = TimerResolution::new();
    shared.set(Phase::Connected, "Local virtual controller ready");
    repaint();
    let epoch = Instant::now();
    let mut schedule = crate::input_timing::InputSchedule::default();
    while !shared.stopped() {
        if schedule.due(epoch.elapsed().as_micros(), shared.input_hz.load(Ordering::Relaxed)) {
            let (frame, timing) = shared.prepare_frame();
            output(&frame)?;
            shared.handoff(timing);
            shared.frames_sent.fetch_add(1, Ordering::Relaxed);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    output(&PadFrame::default())
}

#[cfg(windows)]
struct TimerResolution(bool);
#[cfg(windows)]
impl TimerResolution {
    fn new() -> Self { Self(unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) == 0 }) }
}
#[cfg(windows)]
impl Drop for TimerResolution {
    fn drop(&mut self) { if self.0 { unsafe { windows_sys::Win32::Media::timeEndPeriod(1); } } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mapper::Mapper, profile::{builtin_profiles, Action}};
    #[test]
    fn local_output_uses_selected_bindings_and_suspends_to_neutral_without_network() {
        let mut profile = builtin_profiles().remove(0);
        profile.layers[0].bindings.clear();
        profile.layers[0].bindings.push(crate::profile::Binding {
            input: "LCtrl".into(), action: Action::RightShoulder, extra_actions: vec![Action::LeftThumb],
            walk: None, mode: crate::profile::BindMode::Hold, switch_layer: None, label: String::new(),
        });
        let shared = Shared::new(Mapper::new(profile));
        shared.native_event(Instant::now(), |m,now| m.press("LCtrl",now));
        let repaint: Repaint = Arc::new(|| {});
        let mut frames = vec![];
        send_frames(&shared, &repaint, |f| {
            frames.push(*f);
            if frames.len() == 1 { shared.set_mapping_enabled(false); }
            if frames.len() == 2 { shared.stop(); }
            Ok(())
        }).unwrap();
        assert!(frames[0].pressed(Action::RightShoulder) && frames[0].pressed(Action::LeftThumb));
        assert_eq!(frames[1], PadFrame::default());
        assert_eq!(*frames.last().unwrap(), PadFrame::default());
        assert_eq!(shared.video_frames.load(Ordering::Relaxed), 0);
        assert_eq!(report(&frames[0]).w_buttons, 0x0240);
    }
    #[test]
    fn output_failure_is_reported_instead_of_counted_as_a_successful_frame() {
        let shared = Shared::new(Mapper::new(builtin_profiles().remove(0)));
        let repaint: Repaint = Arc::new(|| {});
        assert_eq!(send_frames(&shared, &repaint, |_| Err(42)), Err(42));
        assert_eq!(shared.frames_sent.load(Ordering::Relaxed),0);
    }
}
