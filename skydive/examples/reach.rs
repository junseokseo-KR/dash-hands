//! Checks from any device that the sign-in server can be reached. A made-up token must be refused.
fn main() {
    let fake = br#"{"token":"x","account":null,"refresh":"x","expires":0}"#;
    let start = std::time::Instant::now();
    match skydive::login::Login::load(fake).unwrap().refreshed() {
        Ok(_) => println!("unexpected"),
        Err(error) => println!("{error} after {} ms", start.elapsed().as_millis()),
    }
}
