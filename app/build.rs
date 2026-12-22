//! Draws Hands once, so that the phone only has to unpack pictures.
use std::{env, fs, path::Path, thread};

fn main() {
    println!("cargo::rerun-if-changed=src");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    let out = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
    fs::write(out.join("build.txt"), now.to_string()).unwrap();
    let drawing = include_str!("../hands/src/lib.rs");
    if fs::read_to_string(out.join("drawing.txt")).is_ok_and(|old| old == drawing) { return }
    let packed: Vec<Vec<u8>> = thread::scope(|scope| {
        let jobs: Vec<_> = hands::poses().into_iter().map(|p| scope.spawn(move || miniz_oxide::deflate::compress_to_vec(&p.draw(), 9))).collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    let mut all = Vec::new();
    for p in &packed { all.extend((p.len() as u32).to_le_bytes()); all.extend(p) }
    fs::write(out.join("hands.bin"), all).unwrap();
    fs::write(out.join("drawing.txt"), drawing).unwrap();
}
