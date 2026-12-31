//! A stand-alone sandbox helper, for mm-sandbox's own tests of the helper process. The app uses
//! its own binary instead (`mm-app` calls `run_worker_if_asked` first thing).

fn main() {
    if !mm_sandbox::run_worker_if_asked() {
        eprintln!(
            "mm-sandbox-worker: start me with {}",
            mm_sandbox::WORKER_FLAG
        );
        std::process::exit(2);
    }
}
