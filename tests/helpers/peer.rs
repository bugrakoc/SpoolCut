//! A native peer keeps protocol fault injection independent of shell and
//! interpreter associations on Windows. The harness supplies versioned frames.
use std::{env, io};

fn main() {
    println!("{}", env::var("HELLO").unwrap());
    let mut job = String::new();
    io::stdin().read_line(&mut job).unwrap();
    assert!(!job.is_empty());
    if let Ok(complete) = env::var("COMPLETE") {
        println!("{complete}");
    }
    println!("invalid");
}
