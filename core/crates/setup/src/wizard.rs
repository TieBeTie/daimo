//! The steps of the installer window as a pure state machine: what each button does, with no screen, so it is tested.
//! Welcome → where to install → the folder of notes → fetching (no way back) → done.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Folder,
    Notes,
    Fetching,
    Done,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wizard {
    pub step: Step,
    /// the folder the program goes into; None is the usual place of Windows (drive C:)
    pub install_into: Option<PathBuf>,
    /// the folder of notes; None is Documents\Daimo
    pub notes: Option<PathBuf>,
    /// files fetched of files to fetch
    pub fetched: usize,
    pub total: usize,
    /// what the installation does now, and the bytes of the transfer of that stage
    pub stage: Stage,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// a shortcut on the desktop too (the checkbox of the installer)
    pub desktop: bool,
}

pub const MB: u64 = 1024 * 1024;

/// The stages of the installation, in their order, shown as a list under the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Download,
    Unpack,
    Models,
    Shortcut,
}

pub const STAGES: [Stage; 4] = [Stage::Download, Stage::Unpack, Stage::Models, Stage::Shortcut];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Done,
    Now,
    Later,
}

fn size(bytes: u64, gb: bool) -> String {
    if gb {
        format!("{:.1}", bytes as f64 / (1024.0 * MB as f64))
    } else {
        format!("{}", (bytes as f64 / MB as f64).round() as u64)
    }
}

/// "64 of 173 MB, 8.0 MB/s, 14 s left": the transfer so far, from its bytes and the seconds it has run.
pub fn transfer_line(done: u64, total: u64, secs: f64) -> String {
    if total == 0 {
        return format!("{} MB", size(done, false));
    }
    let gb = total >= 1024 * MB;
    let unit = if gb { "GB" } else { "MB" };
    let sizes = format!("{} of {} {unit}", size(done, gb), size(total, gb));
    if done == 0 || secs <= 0.0 {
        return sizes;
    }
    let speed = done as f64 / MB as f64 / secs;
    let left = (total.saturating_sub(done)) as f64 / MB as f64 / speed;
    let left = if left < 60.0 { format!("{} s", left.round() as u64) } else { format!("{} min", (left / 60.0).round() as u64) };
    format!("{sizes}, {speed:.1} MB/s, {left} left")
}

impl Default for Wizard {
    fn default() -> Self {
        Wizard { step: Step::Welcome, install_into: None, notes: None, fetched: 0, total: 0, stage: Stage::Download, bytes_done: 0, bytes_total: 0, desktop: true }
    }
}

impl Wizard {
    /// Next; from Notes it starts the fetching, which only `finish` leaves.
    pub fn next(&mut self) {
        self.step = match self.step {
            Step::Welcome => Step::Folder,
            Step::Folder => Step::Notes,
            Step::Notes => Step::Fetching,
            s => s,
        };
    }

    /// Back is not offered once the files are being fetched or the installation is done.
    pub fn back(&mut self) {
        self.step = match self.step {
            Step::Folder => Step::Welcome,
            Step::Notes => Step::Folder,
            s => s,
        };
    }

    pub fn can_go_back(&self) -> bool {
        matches!(self.step, Step::Folder | Step::Notes)
    }

    pub fn progress(&mut self, fetched: usize, total: usize) {
        self.fetched = fetched;
        self.total = total;
    }

    /// 0.0 to 1.0 for the bar; an empty list of files is not "done" before it is known.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.fetched as f32 / self.total as f32 }
    }

    /// A new stage begins: its transfer starts from nothing.
    pub fn stage(&mut self, s: Stage) {
        self.stage = s;
        self.bytes_done = 0;
        self.bytes_total = 0;
    }

    /// Done, now or later, against the stage of the moment.
    pub fn mark(&self, s: Stage) -> Mark {
        if self.step == Step::Done || s < self.stage {
            Mark::Done
        } else if s == self.stage {
            Mark::Now
        } else {
            Mark::Later
        }
    }

    pub fn finish(&mut self) {
        self.step = Step::Done;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_shortcut_is_ticked_until_the_person_unticks_it() {
        assert!(Wizard::default().desktop);
    }

    #[test]
    fn the_steps_go_forward_and_back_until_the_files_are_fetched() {
        let mut w = Wizard::default();
        assert_eq!(w.step, Step::Welcome);
        assert!(!w.can_go_back());
        w.next();
        assert_eq!((w.step, w.can_go_back()), (Step::Folder, true));
        w.next();
        assert_eq!(w.step, Step::Notes);
        w.back();
        assert_eq!(w.step, Step::Folder);
        w.next();
        w.next();
        assert_eq!((w.step, w.can_go_back()), (Step::Fetching, false), "no way back from the fetching");
        w.back();
        assert_eq!(w.step, Step::Fetching);
        w.finish();
        assert_eq!((w.step, w.can_go_back()), (Step::Done, false));
    }

    #[test]
    fn the_bar_follows_the_fetched_files_and_does_not_divide_by_zero() {
        let mut w = Wizard::default();
        assert_eq!(w.fraction(), 0.0);
        w.progress(10, 40);
        assert_eq!(w.fraction(), 0.25);
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    #[test]
    fn a_transfer_says_how_much_how_fast_and_how_long_is_left() {
        assert_eq!(transfer_line(64 * MB, 173 * MB, 8.0), "64 of 173 MB, 8.0 MB/s, 14 s left");
        assert_eq!(transfer_line(1536 * MB, 3226 * MB, 60.0), "1.5 of 3.2 GB, 25.6 MB/s, 1 min left");
        assert_eq!(transfer_line(0, 173 * MB, 0.0), "0 of 173 MB");
        assert_eq!(transfer_line(5 * MB, 0, 1.0), "5 MB", "a size the server did not say");
    }

    #[test]
    fn the_stages_are_done_in_order_and_the_current_one_is_marked() {
        let mut w = Wizard::default();
        w.stage(Stage::Unpack);
        assert_eq!(w.mark(Stage::Download), Mark::Done);
        assert_eq!(w.mark(Stage::Unpack), Mark::Now);
        assert_eq!(w.mark(Stage::Models), Mark::Later);
    }
}

/// Done, now or later, of a stage against the stage of the moment.
pub fn mark_of(now: Stage, s: Stage) -> Mark {
    if s < now {
        Mark::Done
    } else if s == now {
        Mark::Now
    } else {
        Mark::Later
    }
}
