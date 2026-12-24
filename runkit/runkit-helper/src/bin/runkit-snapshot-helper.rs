//! `runkit-snapshot-helper`: like `runkit-helper`, for snapper snapshots of `/`. A program of its
//! own, so that its password dialog says what it is for (SECURITY.md section 7.6).

fn main() -> std::process::ExitCode {
    runkit_helper::start("runkit-snapshot-helper", runkit_helper::snapshots::run)
}
