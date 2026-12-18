//! The one listening socket (04 M1, T14.1; 01 §6.4; research/localhost-
//! security.md A.1): `127.0.0.1` on a port the OS picks. Any other address
//! is a hard error here, in code, whatever the caller asks for.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use tokio::net::TcpListener;

/// The only address the service binds: `127.0.0.1:0`.
pub const LOOPBACK: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// Why a bind was refused or failed.
#[derive(Debug, thiserror::Error)]
pub enum BindError {
    /// Not `127.0.0.1:0` (04 M1: no LAN, no `0.0.0.0`, no IPv6, no fixed
    /// port).
    #[error("the editor listens only on 127.0.0.1 with a port the system picks, not {0}")]
    Refused(SocketAddr),
    /// The OS refused.
    #[error("cannot listen on 127.0.0.1: {0}")]
    Io(#[from] std::io::Error),
}

/// Checks that `addr` is exactly [`LOOPBACK`].
pub fn check(addr: SocketAddr) -> Result<(), BindError> {
    if addr == LOOPBACK {
        Ok(())
    } else {
        Err(BindError::Refused(addr))
    }
}

/// Binds `addr`, which must be [`LOOPBACK`], and returns the listener and
/// its port.
pub async fn bind(addr: SocketAddr) -> Result<(TcpListener, u16), BindError> {
    check(addr)?;
    let listener = TcpListener::bind(addr).await?;
    let local = listener.local_addr()?;
    // The OS bound what we asked; checked again rather than assumed.
    if local.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) || local.port() == 0 {
        return Err(BindError::Refused(local));
    }
    Ok((listener, local.port()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// 04 M1, T14.1: every address but `127.0.0.1:0` is refused.
    #[tokio::test]
    async fn m1_non_loopback_bind_is_refused() {
        for a in [
            "0.0.0.0:0",
            "127.0.0.1:8080",
            "127.0.0.2:0",
            "[::1]:0",
            "[::]:0",
            "192.168.1.2:0",
        ] {
            let addr: SocketAddr = a.parse().unwrap();
            assert!(
                matches!(bind(addr).await, Err(BindError::Refused(_))),
                "{a}"
            );
        }
    }

    #[tokio::test]
    async fn m1_loopback_bind_gets_a_port() {
        let (l, port) = bind(LOOPBACK).await.unwrap();
        assert_ne!(port, 0);
        assert_eq!(l.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
    }
}
