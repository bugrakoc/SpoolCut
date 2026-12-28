//! Forward source inspection and block only the staged packet hash check.
//! A native executable keeps the same parent relationship on both platforms.
use std::{env, fs, path::PathBuf, process, thread, time::Duration};

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "-show_data_hash")
        && args
            .iter()
            .any(|a| a.to_string_lossy().contains(".spoolcut-"))
    {
        let marker = PathBuf::from(env::var_os("MARKER").unwrap());
        let temporary = marker.with_extension("tmp");
        fs::write(&temporary, process::id().to_string()).unwrap();
        fs::rename(temporary, &marker).unwrap();
        for _ in 0..600 {
            if !marker.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if marker.exists() {
            process::exit(1);
        }
    }
    let status = process::Command::new(env::var_os("REAL_PROBE").unwrap())
        .args(args)
        .status()
        .unwrap();
    process::exit(status.code().unwrap_or(1));
}
