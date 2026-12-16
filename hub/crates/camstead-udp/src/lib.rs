//! The hub's UDP sockets.
//!
//! On Windows, when a datagram a UDP socket sent comes back as an ICMP "port
//! unreachable" (or "TTL expired"), the socket's next read fails with
//! `ConnectionReset` (WSAECONNRESET) or `NetworkReset` (WSAENETRESET). Linux
//! and macOS never report it on an unconnected socket. A read loop that ends
//! on any error then ends its session: a camera's checks to closed ports, a
//! WebRTC peer that went away, a fake that stopped. Every UDP socket the hub
//! opens comes from here, which turns both reports off on Windows
//! (`SIO_UDP_CONNRESET` and `SIO_UDP_NETRESET` set to `FALSE`) and does
//! nothing elsewhere. `hub/clippy.toml` refuses the plain binds, so a new
//! socket can't skip it (`hub/agent-notes/platforms.md` "Traps: macOS and
//! Windows").

use std::io;

/// A std UDP socket bound to `addr`, with Windows' resets off.
pub fn bind_std<A: std::net::ToSocketAddrs>(addr: A) -> io::Result<std::net::UdpSocket> {
    #[allow(clippy::disallowed_methods)]
    let socket = std::net::UdpSocket::bind(addr)?;
    ignore_resets(&socket)?;
    Ok(socket)
}

/// A tokio UDP socket bound to `addr`, with Windows' resets off.
pub async fn bind<A: tokio::net::ToSocketAddrs>(addr: A) -> io::Result<tokio::net::UdpSocket> {
    #[allow(clippy::disallowed_methods)]
    let socket = tokio::net::UdpSocket::bind(addr).await?;
    ignore_resets(&socket)?;
    Ok(socket)
}

/// `socket` (made with socket2, say) for tokio: Windows' resets off and
/// non-blocking, as tokio needs. Call it inside a tokio runtime.
pub fn from_std(socket: std::net::UdpSocket) -> io::Result<tokio::net::UdpSocket> {
    ignore_resets(&socket)?;
    socket.set_nonblocking(true)?;
    #[allow(clippy::disallowed_methods)]
    tokio::net::UdpSocket::from_std(socket)
}

/// Something with a socket handle: std's, tokio's and socket2's sockets.
#[cfg(windows)]
pub trait AsSocket: std::os::windows::io::AsSocket {}
#[cfg(windows)]
impl<T: std::os::windows::io::AsSocket> AsSocket for T {}
/// Something with a socket handle: std's, tokio's and socket2's sockets.
#[cfg(not(windows))]
pub trait AsSocket {}
#[cfg(not(windows))]
impl<T> AsSocket for T {}

/// Turns Windows' ICMP resets off on a UDP socket made elsewhere (a
/// socket2 socket before it is bound or converted). Nothing elsewhere.
#[cfg(windows)]
pub fn ignore_resets<S: AsSocket>(socket: &S) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{SIO_UDP_CONNRESET, SIO_UDP_NETRESET, SOCKET, SOCKET_ERROR, WSAGetLastError, WSAIoctl};
    let raw = socket.as_socket().as_raw_socket() as SOCKET;
    for code in [SIO_UDP_CONNRESET, SIO_UDP_NETRESET] {
        let off: i32 = 0; // BOOL FALSE: don't report.
        let mut returned = 0u32;
        // SAFETY: `raw` is a live socket borrowed for this call; the input is
        // a 4-byte BOOL on the stack, no output buffer, no overlapped I/O.
        let r = unsafe {
            WSAIoctl(
                raw,
                code,
                (&raw const off).cast(),
                size_of::<i32>() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
                None,
            )
        };
        if r == SOCKET_ERROR {
            // SAFETY: reads the calling thread's last Winsock error.
            return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
        }
    }
    Ok(())
}

/// Turns Windows' ICMP resets off on a UDP socket made elsewhere (a
/// socket2 socket before it is bound or converted). Nothing elsewhere.
#[cfg(not(windows))]
pub fn ignore_resets<S: AsSocket>(_socket: &S) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A port nobody listens on: bound, read, then closed.
    fn closed_port() -> std::net::SocketAddr {
        let s = bind_std("127.0.0.1:0").unwrap();
        s.local_addr().unwrap()
    }

    #[test]
    fn a_datagram_to_a_closed_port_does_not_end_reads_std() {
        let closed = closed_port();
        let me = bind_std("127.0.0.1:0").unwrap();
        me.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let peer = bind_std("127.0.0.1:0").unwrap();
        // The bounce comes back as ICMP port unreachable on loopback.
        me.send_to(b"anyone?", closed).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        peer.send_to(b"hello", me.local_addr().unwrap()).unwrap();
        let mut buf = [0u8; 16];
        let (n, from) = me.recv_from(&mut buf).expect("still reading after the bounce");
        assert_eq!(&buf[..n], b"hello");
        assert_eq!(from, peer.local_addr().unwrap());
    }

    #[tokio::test]
    async fn a_datagram_to_a_closed_port_does_not_end_reads_tokio() {
        let closed = closed_port();
        let me = bind("127.0.0.1:0").await.unwrap();
        let peer = bind("127.0.0.1:0").await.unwrap();
        for _ in 0..3 {
            me.send_to(b"anyone?", closed).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        peer.send_to(b"hello", me.local_addr().unwrap()).await.unwrap();
        let mut buf = [0u8; 16];
        let (n, _) = tokio::time::timeout(Duration::from_secs(5), me.recv_from(&mut buf))
            .await
            .expect("an answer in time")
            .expect("still reading after the bounce");
        assert_eq!(&buf[..n], b"hello");
    }

    #[tokio::test]
    async fn a_std_socket_converted_for_tokio_keeps_reading() {
        let closed = closed_port();
        #[allow(clippy::disallowed_methods)]
        let plain = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let me = from_std(plain).unwrap();
        let peer = bind("127.0.0.1:0").await.unwrap();
        me.send_to(b"anyone?", closed).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        peer.send_to(b"hello", me.local_addr().unwrap()).await.unwrap();
        let mut buf = [0u8; 16];
        let (n, _) = tokio::time::timeout(Duration::from_secs(5), me.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf[..n], b"hello");
    }

    /// Proves the test above can see the problem: a plain socket on
    /// Windows does fail its read after the bounce.
    #[cfg(windows)]
    #[test]
    fn a_plain_windows_socket_does_report_the_bounce() {
        let closed = closed_port();
        #[allow(clippy::disallowed_methods)]
        let me = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        me.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        me.send_to(b"anyone?", closed).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let mut buf = [0u8; 16];
        let err = me.recv_from(&mut buf).expect_err("Windows reports the bounce");
        assert_eq!(err.kind(), io::ErrorKind::ConnectionReset);
    }
}
