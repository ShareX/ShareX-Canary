//! Every monitor grabbed at once: xcap's GDI capture (`BitBlt`, `GetDIBits`, then BGRA to RGBA) of one monitor does
//! not wait for the others, so each monitor gets its own thread.

use crate::MonitorInfo;
use image::RgbaImage;

/// An xcap monitor handed to a grab thread. xcap's Windows monitor is an `HMONITOR`, a desktop-wide handle that any
/// thread may use; its raw pointer is what keeps it from being `Send`.
struct Monitor<'a>(&'a xcap::Monitor, &'a MonitorInfo);

unsafe impl Send for Monitor<'_> {}

impl Monitor<'_> {
    fn grab(self) -> anyhow::Result<RgbaImage> {
        crate::grab_monitor(self.0, self.1)
    }
}

/// [`crate::grab_monitors_in_turn`] with one thread per monitor: the same images in the same order, and the error of
/// the first monitor that failed, in monitor order.
pub(crate) fn grab_monitors(
    list: &[xcap::Monitor],
    infos: &[MonitorInfo],
) -> anyhow::Result<Vec<RgbaImage>> {
    if list.len() < 2 {
        return crate::grab_monitors_in_turn(list, infos);
    }
    std::thread::scope(|s| {
        let grabs: Vec<_> = list
            .iter()
            .zip(infos)
            .map(|(m, info)| {
                let monitor = Monitor(m, info);
                s.spawn(move || monitor.grab())
            })
            .collect();
        grabs
            .into_iter()
            .map(|g| {
                g.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}
