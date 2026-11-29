//! Build two webrtc-rs PeerConnections that both ask for UDP 127.0.0.1:38250 (the SFU model:
//! one media port shared by every client connection). Prints what build() returns for each.
use std::sync::Arc;
use webrtc::peer_connection::{PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler};

struct H;
#[async_trait::async_trait]
impl PeerConnectionEventHandler for H {}

#[tokio::main]
async fn main() {
    let addr = "127.0.0.1:38250".to_string();
    let pc1 = PeerConnectionBuilder::new().with_handler(Arc::new(H)).with_udp_addrs(vec![addr.clone()]).build().await;
    println!("pc1 build on {addr}: {}", if pc1.is_ok() { "Ok".to_string() } else { format!("Err({:?})", pc1.as_ref().err()) });
    let pc2 = PeerConnectionBuilder::new().with_handler(Arc::new(H)).with_udp_addrs(vec![addr.clone()]).build().await;
    match &pc2 {
        Ok(_) => println!("pc2 build on {addr}: Ok"),
        Err(e) => println!("pc2 build on {addr}: Err({e})"),
    }
    if let Ok(pc) = pc1 { let _ = pc.close().await; }
    if let Ok(pc) = pc2 { let _ = pc.close().await; }
}
