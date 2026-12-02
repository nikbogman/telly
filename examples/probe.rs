// Lists the H96 remote's HID collections, then prints every report from all of them for 40 s.
use std::time::{Duration, Instant};
fn main() {
    let api = hidapi::HidApi::new().unwrap();
    let devs: Vec<_> = api.device_list().filter(|d| d.vendor_id() == 0x2B54 && d.product_id() == 0x1600).collect();
    for d in &devs { println!("page {:#06x} usage {:#06x} {:?}", d.usage_page(), d.usage(), d.path()); }
    let opened: Vec<_> = devs.iter().filter_map(|d| d.open_device(&api).ok().map(|h| (d.usage_page(), h))).collect();
    println!("opened {} of {}", opened.len(), devs.len());
    let end = Instant::now() + Duration::from_secs(180);
    let mut buf = [0u8; 64];
    while Instant::now() < end {
        for (page, h) in &opened {
            if let Ok(n) = h.read_timeout(&mut buf, 10) { if n > 0 { println!("{:5.1}s page {:#06x}: {:02x?}", (Instant::now() + Duration::from_secs(180) - end).as_secs_f32(), page, &buf[..n]); } }
        }
    }
}
