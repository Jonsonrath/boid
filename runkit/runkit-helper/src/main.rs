//! `runkit-helper`: installed as /usr/libexec/runkit-helper and run as root by pkexec for the
//! desktop GUI. It takes no arguments and reads no environment variable; the request is JSON on
//! stdin (SECURITY.md section 7).

fn main() -> std::process::ExitCode {
    runkit_helper::start("runkit-helper", runkit_helper::run)
}
