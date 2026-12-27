//! Has libmpv built from source, once for all kinds of builds, and links it into the program.
use std::{
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    process::{Command, exit},
};

const INPUTS: [&str; 3] = ["build.sh", "sources.txt", "functions.txt"];

fn main() {
    let here = env::var("CARGO_MANIFEST_DIR").unwrap();
    let out = env::var("OUT_DIR").unwrap();
    let mut hasher = DefaultHasher::new();
    env::var("TARGET").unwrap().hash(&mut hasher);
    for input in INPUTS {
        println!("cargo::rerun-if-changed={input}");
        fs::read(input).unwrap().hash(&mut hasher);
    }
    if env::var("TARGET") != env::var("HOST") {
        println!("cargo::error=libmpv can only be built for the computer that builds it");
        return;
    }
    let work = Path::new(&here).join("../../target/libmpv");
    fs::create_dir_all(&work).unwrap();
    let object = work.join(format!("{:016x}.o", hasher.finish()));
    // Another build may be at it, too
    let lock = fs::File::create(work.join("lock")).unwrap();
    lock.lock().unwrap();
    if !object.exists() {
        println!("cargo::warning=Building libmpv, which takes some minutes the first time");
        let log = work.join("log.txt");
        let output = fs::File::create(&log).unwrap();
        let built = Command::new("bash").arg("build.sh").args([&work, &object]).stdout(output.try_clone().unwrap()).stderr(output).status();
        if !built.is_ok_and(|status| status.success()) {
            let log = fs::read_to_string(&log).unwrap_or_default();
            let lines: Vec<_> = log.lines().collect();
            eprintln!("{}", lines[lines.len().saturating_sub(30)..].join("\n"));
            exit(1);
        }
    }
    let library = Path::new(&out).join("libavocado_libmpv.a");
    let _ = fs::remove_file(&library);
    let packed = Command::new("ar").arg("rcs").args([&library, &object]).status();
    assert!(packed.is_ok_and(|status| status.success()), "ar failed");
    println!("cargo::rustc-link-search=native={out}");
    println!("cargo::rustc-link-lib=static=avocado_libmpv");
    println!("cargo::rustc-link-lib=m");
}
