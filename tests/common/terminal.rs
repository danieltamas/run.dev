use super::*;
use std::io::{Read, Write};
use std::os::fd::FromRawFd;

pub struct Terminal { pub master: File, child: Child, pub output: String }
pub fn pty_pair() -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize { ws_row: 40, ws_col: 140, ws_xpixel: 0, ws_ypixel: 0 };
    assert_eq!(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) }, 0);
    unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) }
}
impl Terminal {
    pub fn open(lab: &Lab, args: &[&str]) -> Self {
        let (master, slave) = pty_pair();
        use std::os::fd::AsRawFd;
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK); }
        let mut command = lab.command("rundev");
        command.args(args).stdin(slave.try_clone().unwrap()).stdout(slave.try_clone().unwrap()).stderr(slave);
        unsafe { command.pre_exec(|| {
            if libc::setsid() < 0 { return Err(std::io::Error::last_os_error()); }
            if libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 { return Err(std::io::Error::last_os_error()); }
            Ok(())
        }); }
        let child = command.spawn().unwrap();
        Self { master, child, output: String::new() }
    }
    pub fn send(&mut self, keys: &str) { self.master.write_all(keys.as_bytes()).unwrap(); }
    pub fn read(&mut self) {
        let mut buffer = [0; 8192];
        loop {
            match self.master.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => self.output.push_str(&String::from_utf8_lossy(&buffer[..n])),
            }
        }
    }
    pub fn contains(&mut self, value: &str) { poll(|| { self.read(); self.output.contains(value) }); }
    pub fn quit_leaving_running(&mut self) {
        self.send("ql"); self.exited();
    }
    pub fn exited(&mut self) {
        let mut status = None;
        // clock-wait: bounded client exit, draining the PTY so output cannot block shutdown.
        poll(|| { self.read(); status = self.child.try_wait().unwrap(); status.is_some() });
        assert!(status.unwrap().success(), "TUI did not exit successfully: {}", self.output);
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGTERM); }
        let end = Instant::now() + Duration::from_millis(100);
        while Instant::now() < end && self.child.try_wait().ok().flatten().is_none() {
            self.read();
            std::thread::sleep(Duration::from_millis(10));
        }
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL); }
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            self.read();
            if self.child.try_wait().ok().flatten().is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
