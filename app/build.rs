//! Draws Hands once, so that the phone only has to unpack pictures.
use std::{env, fs, path::Path, thread};

fn main() {
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed=kws");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    let out = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
    fs::write(out.join("build.txt"), now.to_string()).unwrap();
    let drawing = concat!(include_str!("../hands/src/lib.rs"), include_str!("../hands/src/greeting.rs"));
    if fs::read_to_string(out.join("drawing.txt")).is_ok_and(|old| old == drawing) { return }
    let cursor = hands::poses();
    let greetings: Vec<_> = hands::greeting::frames().collect();
    let mut packed = Vec::new();
    let workers = thread::available_parallelism().map_or(4, usize::from).min(12);
    let count = cursor.len() + greetings.len();
    for start in (0..count).step_by(workers) {
        thread::scope(|scope| {
            let jobs: Vec<_> = (start..count.min(start + workers)).map(|i| {
                let (cursor, greetings) = (&cursor, &greetings);
                scope.spawn(move || {
                    let pixels = match cursor.get(i) {
                        Some(p) => p.draw(),
                        None => hands::greeting::draw(greetings[i - cursor.len()]),
                    };
                    miniz_oxide::deflate::compress_to_vec(&pixels, 9)
                })
            }).collect();
            packed.extend(jobs.into_iter().map(|j| j.join().unwrap()));
        });
    }
    let mut all = Vec::new();
    for p in &packed { all.extend((p.len() as u32).to_le_bytes()); all.extend(p) }
    fs::write(out.join("hands.bin"), all).unwrap();
    fs::write(out.join("drawing.txt"), drawing).unwrap();
}
