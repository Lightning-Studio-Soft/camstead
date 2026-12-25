//! async-io, which every Matter socket waits on, tells a slow task that its
//! socket has data (the patch in `hub/vendor/README.md`).

use std::{
    future::poll_fn,
    io::Write,
    net::{TcpListener, TcpStream},
    task::Poll,
    thread::sleep,
    time::Duration,
};

use async_io::Async;

/// Without the patch, a task that polls after the reactor is waiting again
/// is woken for ever and never told the socket is readable.
#[test]
fn a_slow_task_hears_that_its_socket_is_readable() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut sender = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let socket = Async::new(listener.accept().unwrap().0).unwrap();
    sender.write_all(b"x").unwrap();

    let mut polls = 0;
    let heard = futures_lite::future::block_on(poll_fn(|cx| {
        polls += 1;
        // Long enough for async-io's thread to be back in its wait.
        sleep(Duration::from_millis(20));
        match socket.poll_readable(cx) {
            Poll::Ready(ready) => Poll::Ready(ready.is_ok()),
            Poll::Pending if polls == 50 => Poll::Ready(false),
            Poll::Pending => Poll::Pending,
        }
    }));

    assert!(heard, "woken {polls} times, never told there was data");
}
