//! An OpenSubsonic server to try things with: `cargo run -p avocado-testkit --example subsonic`.
use avocado_testkit::subsonic::{KEY, PASSWORD, Subsonic, Traits, USER};

#[tokio::main]
async fn main() {
    let port = std::env::args().nth(1).and_then(|port| port.parse().ok()).unwrap_or(4040);
    let server = Subsonic::start(([127, 0, 0, 1], port).into(), Traits::default()).await;
    println!("{}\nUser name: {USER}\nPassword: {PASSWORD}\nAPI key: {KEY}", server.address);
    std::future::pending::<()>().await;
}
