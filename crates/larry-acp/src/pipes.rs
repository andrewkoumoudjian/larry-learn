//! The bridge between a child process's blocking pipes and the SDK's `futures` streams.
//!
//! The SDK writes newline-delimited JSON into an `AsyncWrite` and reads it from an `AsyncRead`.
//! A child's stdin and stdout are blocking `std::io` handles, so each direction gets one thread and
//! one channel: reading is pulled from a `futures` mpsc by [`ChannelReader`], writing is pushed into
//! a `std::sync` mpsc that [`ChannelWriter`]'s thread drains. Nothing here knows about the protocol.

use std::io::{self, Read, Write};
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::channel::mpsc;
use futures::{AsyncRead, AsyncWrite, Stream};

/// Chunk size for reads off the child's stdout.
const CHUNK: usize = 8 * 1024;

enum Outgoing {
    Bytes(Vec<u8>),
    Close,
}

/// An [`AsyncRead`] fed by a thread that owns a blocking reader.
pub struct ChannelReader {
    chunks: mpsc::UnboundedReceiver<io::Result<Vec<u8>>>,
    chunk: Vec<u8>,
    offset: usize,
}

impl ChannelReader {
    /// Spawn the thread that reads `reader` to its end.
    ///
    /// The thread ends at EOF, on a read error (forwarded as one `Err`), or when the receiving
    /// side is dropped.
    #[must_use]
    pub fn spawn<R: Read + Send + 'static>(mut reader: R) -> Self {
        let (tx, chunks) = mpsc::unbounded();
        // A failed spawn drops the closure, and with it the sender: the reader then sees EOF.
        drop(std::thread::Builder::new()
            .name("larry-acp-read".into())
            .spawn(move || {
                let mut buffer = vec![0_u8; CHUNK];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(read) => {
                            if tx.unbounded_send(Ok(buffer[..read].to_vec())).is_err() {
                                break;
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => {
                            if tx.unbounded_send(Err(error)).is_err() {
                                break;
                            }
                            break;
                        }
                    }
                }
            }));
        Self {
            chunks,
            chunk: Vec::new(),
            offset: 0,
        }
    }
}

impl AsyncRead for ChannelReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        loop {
            if this.offset < this.chunk.len() {
                let take = (this.chunk.len() - this.offset).min(buf.len());
                let end = this.offset + take;
                buf[..take].copy_from_slice(&this.chunk[this.offset..end]);
                this.offset = end;
                return Poll::Ready(Ok(take));
            }
            match Pin::new(&mut this.chunks).poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => {
                    this.chunk = chunk;
                    this.offset = 0;
                }
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Err(error)),
                // The thread ended: stdin/stdout of the child is at EOF.
                Poll::Ready(None) => return Poll::Ready(Ok(0)),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// An [`AsyncWrite`] that hands its bytes to a thread owning a blocking writer.
pub struct ChannelWriter {
    outgoing: std::sync::mpsc::Sender<Outgoing>,
}

impl ChannelWriter {
    /// Spawn the thread that writes `writer`, flushing after every chunk.
    #[must_use]
    pub fn spawn<W: Write + Send + 'static>(mut writer: W) -> Self {
        let (outgoing, incoming) = std::sync::mpsc::channel::<Outgoing>();
        // A failed spawn drops the receiver, so the first write reports a broken pipe.
        drop(std::thread::Builder::new()
            .name("larry-acp-write".into())
            .spawn(move || {
                while let Ok(message) = incoming.recv() {
                    match message {
                        Outgoing::Bytes(bytes) => {
                            if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                                break;
                            }
                        }
                        // Dropping the writer closes the child's stdin, which is how an ACP
                        // agent is told the client is done.
                        Outgoing::Close => break,
                    }
                }
            }));
        Self { outgoing }
    }

    fn push(&self, bytes: Vec<u8>) -> io::Result<()> {
        self.outgoing
            .send(Outgoing::Bytes(bytes))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the agent's stdin is closed"))
    }
}

impl AsyncWrite for ChannelWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.get_mut().push(buf.to_vec()).map_or_else(
            |error| Poll::Ready(Err(error)),
            |()| Poll::Ready(Ok(buf.len())),
        )
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        // Every chunk is written and flushed by the thread as it arrives.
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.get_mut().outgoing.send(Outgoing::Close).is_err() {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the agent's stdin is closed",
            )));
        }
        Poll::Ready(Ok(()))
    }
}
