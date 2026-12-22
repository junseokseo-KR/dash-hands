//! Writes all pictures side by side as raw RGBA, for a look at them.
fn main() {
    let all: Vec<_> = hands::poses().iter().map(|p| p.draw()).collect();
    let mut out = Vec::new();
    for line in all.chunks(8) { for y in 0..hands::SIZE { for x in 0..8 {
        let row = hands::SIZE * 4;
        match line.get(x) { Some(p) => out.extend(&p[y * row..(y + 1) * row]), None => out.extend(vec![0; row]) }
    } } }
    std::fs::write(std::env::args().nth(1).unwrap(), &out).unwrap();
    println!("{}x{}", 8 * hands::SIZE, out.len() / (32 * hands::SIZE));
}
