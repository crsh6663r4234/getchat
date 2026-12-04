//! Serving the router: the desktop's built-in server and the standalone exe with its self-update restart.

use super::*;

/// Serves the router on `listener`. Handlers get the TCP peer
/// (`ConnectInfo<SocketAddr>`), which the per-client limits start from. The
/// upload sweep runs beside it in a task of its own.
pub async fn serve(listener: tokio::net::TcpListener, mut state: AppState) -> std::io::Result<()> {
    let local = listener.local_addr()?.ip();
    if local.is_loopback() && state.call_media.is_none() {
        let bind = SocketAddr::new(local, 0);
        match call_media::MediaWorker::start(bind, bind) {
            Ok(worker) => state.call_media = Some(worker),
            Err(error) => tracing::warn!(%error, "embedded call transport unavailable"),
        }
    }
    uploads::spawn_upload_sweep(state.clone());
    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}

pub async fn bind_default(
    addr: SocketAddr,
    database_path: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_standalone(addr, database_path, None).await
}

/// How long in-flight requests may finish when the self-updater stops the
/// listener; WebSockets keep running until this process exits.
pub(crate) const SELF_UPDATE_DRAIN: Duration = Duration::from_secs(10);

/// The standalone server (`main.rs`). With `self_update` (its release
/// channel) it also runs the self-updater, which may stop the listener to
/// swap the exe and start it again if the new exe fails (see `self_update`).
pub async fn run_standalone(
    addr: SocketAddr,
    database_path: &str,
    self_update: Option<self_update::UpdateChannel>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let db = open_database(database_path).await?;
    let attachment_dir = env::var_os("GHOSTCHAT_ATTACHMENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(database_path)
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("muhabbet-uploads")
        });
    let mut state = build_state_with_attachment_dir(db, attachment_dir).await;
    state.invite_code = invite_code_from_env();
    if let Some(advertised_ip) = env::var_os("GHOSTCHAT_MEDIA_ADVERTISE_IP") {
        let ip: IpAddr = advertised_ip.to_string_lossy().parse()?;
        // The HTTP reverse proxy often connects over loopback. Media peers
        // instead reach the interface routed to the advertised address.
        let media_bind_ip = match env::var("GHOSTCHAT_MEDIA_BIND_IP") {
            Ok(value) => value.parse()?,
            Err(env::VarError::NotPresent) if ip.is_loopback() => ip,
            Err(env::VarError::NotPresent) if ip.is_ipv4() => {
                std::net::Ipv4Addr::UNSPECIFIED.into()
            }
            Err(env::VarError::NotPresent) => std::net::Ipv6Addr::UNSPECIFIED.into(),
            Err(error) => return Err(error.into()),
        };
        let port = match env::var("GHOSTCHAT_MEDIA_UDP_PORT") {
            Ok(value) => value.parse()?,
            Err(env::VarError::NotPresent) => 38242,
            Err(error) => return Err(error.into()),
        };
        state.call_media = Some(call_media::MediaWorker::start(
            SocketAddr::new(media_bind_ip, port),
            SocketAddr::new(ip, port),
        )?);
    }
    // `control` lives as long as this loop, so `wanted` never closes.
    let (control, mut signals) = self_update::ServeControl::new();
    if let Some(channel) = self_update {
        let rooms = Arc::clone(&state.calls);
        self_update::start(
            state.db.clone(),
            database_path.to_owned(),
            addr,
            control.clone(),
            Arc::new(move || rooms.lock().map_or(true, |active| !active.is_empty())),
            channel,
        );
    }
    // Once for the process: the listener may stop and start for the update.
    uploads::spawn_upload_sweep(state.clone());
    let served = serve_standalone(addr, state, &mut signals).await;
    drop(control);
    served
}

/// Serves until Ctrl+C; releases the port while `signals.wanted` is false
/// (the self-updater swapping the exe) and listens again when it is true.
pub(crate) async fn serve_standalone(
    addr: SocketAddr,
    state: AppState,
    signals: &mut self_update::ServeSignals,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut first_bind = true;
    loop {
        let _ = signals.wanted.wait_for(|wanted| *wanted).await;
        let listener = if first_bind {
            tokio::net::TcpListener::bind(addr).await?
        } else {
            bind_after_failed_update(addr).await?
        };
        first_bind = false;
        tracing::info!(address = %listener.local_addr()?, "GhostChat server listening");
        signals.listening.send_replace(true);
        let (stop_tx, mut stop_rx) = tokio::sync::watch::channel(false);
        let app = router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let mut server = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = stop_rx.wait_for(|stop| *stop).await;
                })
                .await
        });
        let exiting = tokio::select! {
            result = &mut server => {
                result??;
                return Ok(());
            }
            _ = tokio::signal::ctrl_c() => true,
            _ = signals.wanted.wait_for(|wanted| !*wanted) => false,
        };
        stop_tx.send_replace(true);
        if exiting {
            server.await??;
            return Ok(());
        }
        if tokio::time::timeout(SELF_UPDATE_DRAIN, &mut server)
            .await
            .is_err()
        {
            server.abort();
            let _ = server.await;
        }
        signals.listening.send_replace(false);
        tracing::info!("GhostChat server stopped listening for the self-update");
    }
}

/// The new exe was stopped a moment ago, so its port may still be closing.
pub(crate) async fn bind_after_failed_update(
    addr: SocketAddr,
) -> std::io::Result<tokio::net::TcpListener> {
    let mut attempt = 0;
    loop {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => return Ok(listener),
            Err(error) if attempt < 30 => {
                attempt += 1;
                tracing::warn!(%error, "could not listen again yet; retrying");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(error) => return Err(error),
        }
    }
}
