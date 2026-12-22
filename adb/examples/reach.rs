//! Run on a phone: finds its wireless debugging, and shows that an unknown key is turned away.
fn main() {
    let start = std::time::Instant::now();
    let Some(address) = adb::find() else { return println!("not found, {:?}", start.elapsed()) };
    println!("found {address} in {:?}", start.elapsed());
    match adb::Adb::connect(address, &adb::Key::new().unwrap()) {
        Ok(_) => println!("connected without pairing?"),
        Err(error) => println!("refused: {error}"),
    }
}
