//! The end of the terminal. crossterm reads 0 bytes from a dead one and then loops inside
//! `event::poll` for ever, so the main loop would use a whole core and never see SIGHUP.

use std::fs::{File, OpenOptions};
use std::io::{self, IsTerminal};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};

/// Sets `stop` and calls [`detach_if_hung_up`] from a thread as soon as the terminal is gone, with
/// or without a SIGHUP.
pub fn watch(stop: Arc<AtomicBool>) -> io::Result<()> {
    // With redirected input crossterm would open /dev/tty itself, out of reach of the detach.
    if !io::stdin().is_terminal()
        && let Ok(tty) = OpenOptions::new().read(true).write(true).open("/dev/tty")
    {
        dup2_stdin(&tty)?;
    }
    let tty = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    std::thread::Builder::new()
        .name("hangup".into())
        .spawn(move || {
            if wait_for_hangup(&tty, None) {
                stop.store(true, Ordering::Relaxed);
                detach_if_hung_up();
            }
        })?;
    Ok(())
}

/// Replaces the standard streams of a dead terminal: reading then says "nothing yet", which lets
/// `event::poll` return, and writing succeeds (a failing `eprintln!` would panic before a running
/// build is cancelled).
pub fn detach_if_hung_up() {
    if !wait_for_hangup(io::stdin(), Some(Timespec::default())) {
        return;
    }
    if let Err(e) = detach() {
        tracing::error!("cannot detach from the dead terminal: {e}");
        std::process::exit(1);
    }
}

fn detach() -> io::Result<()> {
    let (silent, peer) = UnixStream::pair()?;
    silent.set_nonblocking(true)?;
    // Stays open: without its peer the socket would read 0 bytes, like the terminal.
    std::mem::forget(peer);
    let null = OpenOptions::new().write(true).open("/dev/null")?;
    dup2_stdin(&silent)?;
    dup2_stdout(&null)?;
    dup2_stderr(&null)?;
    Ok(())
}

/// Whether `tty` hung up within `timeout` (`None`: waits for it). Input does not wake this: a
/// hang-up is reported although no event is asked for.
fn wait_for_hangup(tty: impl AsFd, timeout: Option<Timespec>) -> bool {
    let mut fds = [PollFd::new(&tty, PollFlags::empty())];
    loop {
        match poll(&mut fds, timeout.as_ref()) {
            Err(Errno::INTR) => {}
            r => {
                return r.is_ok() && fds[0].revents().intersects(PollFlags::HUP | PollFlags::ERR);
            }
        }
    }
}
