// 验证：能否通过 ViGEmBus 创建虚拟 Xbox 手柄并发送状态。
fn main() {
    match xstreampad::vigem::VirtualPad::new() {
        Some(pad) => {
            println!("PAD_OK");
            // 按住 A 键 2 秒，方便用系统工具确认设备存在
            for _ in 0..20 {
                pad.update(xstreampad::vigem::XusbReport {
                    w_buttons: xstreampad::vigem::xusb_buttons(16), // A
                    ..Default::default()
                });
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            println!("SENT_OK");
        }
        None => println!("PAD_FAILED"),
    }
}
