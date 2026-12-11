mod cache;

use std::{
    convert::Infallible,
    ffi::CString,
    io::{self, BufRead, Read},
    num::NonZeroU32,
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{bail, ensure, Context, Result};
use futures_util::stream;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Empty, StreamBody};
use hyper::{
    body::{Bytes, Frame, Incoming},
    header,
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session, SessionOptions,
};
use serde::Deserialize;
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    net::TcpListener,
    sync::{oneshot, Semaphore},
    time::timeout,
};

const MAX_VIDEO: u64 = 2 * 1024 * 1024 * 1024;
const MAX_PIECE_BYTES: u32 = 8 * 1024 * 1024;
const MAX_PIECES: usize = 262_144;
const DISK_RESERVE: u64 = 256 * 1024 * 1024;
type Body = UnsyncBoxBody<Bytes, io::Error>;

#[derive(Deserialize)]
struct Start {
    hash: String,
    #[serde(rename = "fileIdx")]
    file_idx: Option<usize>,
    trackers: Vec<String>,
    token: String,
}

struct Video {
    torrent: Arc<ManagedTorrent>,
    index: usize,
    length: u64,
    mime: &'static str,
}

fn main() {
    if let Err(error) = run() {
        println!("{}", serde_json::json!({"error": error.to_string()}));
    }
}

fn run() -> Result<()> {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("Missing cache directory")?,
    );
    let mut json = String::new();
    io::stdin().lock().take(16384).read_line(&mut json)?;
    let start: Start = serde_json::from_str(&json)?;
    let (closed, shutdown) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        let _ = closed.send(());
    });

    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .context("Impossibile creare la cache sulla TV")?;
    let result = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .and_then(|runtime| {
            runtime.block_on(async {
                tokio::select! {
                    result = serve(start, &dir) => result.map_err(io::Error::other),
                    _ = shutdown => Ok(()),
                }
            })
        });
    let _ = std::fs::remove_dir_all(&dir);
    result?;
    Ok(())
}

async fn serve(start: Start, cache: &Path) -> Result<()> {
    ensure!(
        start.hash.len() == 40 && start.hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "Info hash non valido"
    );
    ensure!(
        start.token.len() == 32 && start.token.bytes().all(|b| b.is_ascii_hexdigit()),
        "Token non valido"
    );
    let trackers = start
        .trackers
        .into_iter()
        .take(12)
        .filter(|url| {
            url.len() <= 1024
                && ["udp://", "https://", "http://"]
                    .iter()
                    .any(|prefix| url.starts_with(prefix))
        })
        .collect::<Vec<_>>();
    let session = Session::new_with_opts(
        cache.to_owned(),
        SessionOptions {
            disable_dht_persistence: true,
            concurrent_init_limit: Some(1),
            ratelimits: librqbit::limits::LimitsConfig {
                upload_bps: NonZeroU32::new(512 * 1024),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .await
    .context("Avvio del motore torrent non riuscito")?;

    let mut magnet = format!("magnet:?xt=urn:btih:{}", start.hash);
    for tracker in &trackers {
        magnet.push_str(
            &url::form_urlencoded::Serializer::new(String::from("&"))
                .append_pair("tr", tracker)
                .finish(),
        );
    }
    let magnet = AddTorrent::from_url(magnet);
    let metadata = timeout(
        Duration::from_secs(30),
        session.add_torrent(
            magnet,
            Some(AddTorrentOptions {
                list_only: true,
                ..Default::default()
            }),
        ),
    )
    .await
    .context("Nessun peer ha risposto entro 30 secondi")?
    .context("Metadati del torrent non disponibili")?;
    let AddTorrentResponse::ListOnly(metadata) = metadata else {
        bail!("Metadati del torrent non validi");
    };
    ensure!(
        (1..=MAX_PIECE_BYTES).contains(&metadata.info.piece_length)
            && metadata.info.pieces.as_ref().len() / 20 <= MAX_PIECES,
        "Metadati del torrent troppo grandi per la TV"
    );
    let mut video = None;
    for (index, file) in metadata.info.iter_file_details()?.enumerate() {
        ensure!(index < 4096, "Torrent con troppi file");
        let attrs = file.attrs();
        ensure!(!attrs.symlink, "Torrent con collegamenti simbolici");
        if attrs.padding
            || file.len == 0
            || start.file_idx.is_some_and(|requested| requested != index)
        {
            continue;
        }
        let name = file.filename.to_string()?;
        let Some(mime) = video_mime(&name) else {
            continue;
        };
        if video.is_none_or(|(_, length, _)| file.len > length) {
            video = Some((index, file.len, mime));
        }
    }
    let (index, length, mime) = video.context("Nessun file video compatibile nel torrent")?;
    ensure!(length <= MAX_VIDEO, "Scegli una sorgente fino a 2 GiB");
    let overhead = 2 * u64::from(metadata.info.piece_length);
    ensure!(
        disk_available(cache)? >= length + overhead + DISK_RESERVE,
        "Spazio insufficiente sulla TV"
    );

    let torrent = session
        .add_torrent(
            AddTorrent::TorrentFileBytes(metadata.torrent_bytes),
            Some(AddTorrentOptions {
                only_files: Some(vec![index]),
                storage_factory: Some(
                    cache::CacheFactory {
                        path: cache.join("pieces"),
                        video_index: index,
                    }
                    .boxed(),
                ),
                initial_peers: Some(metadata.seen_peers),
                trackers: Some(trackers),
                output_folder: Some(cache.to_string_lossy().into_owned()),
                ..Default::default()
            }),
        )
        .await?
        .into_handle()
        .context("Avvio del torrent non riuscito")?;
    torrent
        .wait_until_initialized()
        .await
        .context("Impossibile preparare il file video")?;
    let video = Arc::new(Video {
        torrent,
        index,
        length,
        mime,
    });

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let path: Arc<str> = format!("/{}", start.token).into();
    println!(
        "{}",
        serde_json::json!({"url": format!("http://{}{}", listener.local_addr()?, path)})
    );
    let connections = Arc::new(Semaphore::new(4));
    loop {
        let (socket, _) = listener.accept().await?;
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            continue;
        };
        let video = video.clone();
        let path = path.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let handler = service_fn(|request| async {
                Ok::<_, Infallible>(media(request, &path, &video).await)
            });
            let _ = http1::Builder::new()
                .keep_alive(false)
                .max_buf_size(8192)
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(5))
                .serve_connection(TokioIo::new(socket), handler)
                .await;
        });
    }
}

fn disk_available(path: &Path) -> Result<u64> {
    let pathname = CString::new(path.as_os_str().as_bytes())?;
    let mut info = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // statvfs initializes the output on success and the pathname is NUL-terminated.
    if unsafe { libc::statvfs(pathname.as_ptr(), info.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error())
            .context("Impossibile controllare lo spazio sulla TV");
    }
    let info = unsafe { info.assume_init() };
    let block_size = if info.f_frsize == 0 {
        info.f_bsize
    } else {
        info.f_frsize
    };
    Ok(u64::from(block_size).saturating_mul(info.f_bavail as u64))
}

fn video_mime(name: &str) -> Option<&'static str> {
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => Some("video/mp4"),
        "mkv" => Some("video/x-matroska"),
        "webm" => Some("video/webm"),
        "mov" => Some("video/quicktime"),
        "ts" => Some("video/mp2t"),
        _ => None,
    }
}

fn byte_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let (first, last) = value.strip_prefix("bytes=")?.split_once('-')?;
    if first.is_empty() {
        let suffix: u64 = last.parse().ok()?;
        return (suffix > 0).then(|| (len.saturating_sub(suffix), len - 1));
    }
    let first: u64 = first.parse().ok()?;
    let last = if last.is_empty() {
        len - 1
    } else {
        last.parse::<u64>().ok()?.min(len - 1)
    };
    (first <= last).then_some((first, last))
}

fn empty() -> Body {
    Empty::new().map_err(|never| match never {}).boxed_unsync()
}

fn error(status: StatusCode) -> Response<Body> {
    Response::builder().status(status).body(empty()).unwrap()
}

async fn media(request: Request<Incoming>, path: &str, video: &Video) -> Response<Body> {
    if request.uri().path() != path {
        return error(StatusCode::NOT_FOUND);
    }
    let head = request.method() == Method::HEAD;
    if !head && request.method() != Method::GET {
        return error(StatusCode::METHOD_NOT_ALLOWED);
    }

    let mut response = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, video.mime)
        .header(header::CACHE_CONTROL, "no-store");
    let (start, end) = match request.headers().get(header::RANGE) {
        None => (0, video.length - 1),
        Some(range) => {
            let Some((start, end)) = range
                .to_str()
                .ok()
                .and_then(|value| byte_range(value, video.length))
            else {
                return response
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{}", video.length))
                    .body(empty())
                    .unwrap();
            };
            response = response.status(StatusCode::PARTIAL_CONTENT).header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{}", video.length),
            );
            (start, end)
        }
    };
    let length = end - start + 1;
    response = response.header(header::CONTENT_LENGTH, length);
    if head {
        return response.body(empty()).unwrap();
    }
    let Ok(mut file) = video.torrent.clone().stream(video.index) else {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    };
    if file.seek(io::SeekFrom::Start(start)).await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    }

    let stream = stream::try_unfold((file, length), |(mut file, remaining)| async move {
        if remaining == 0 {
            return Ok(None);
        }
        let mut bytes = vec![0; remaining.min(32 * 1024) as usize];
        let count = timeout(Duration::from_secs(45), file.read(&mut bytes)).await??;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        bytes.truncate(count);
        Ok(Some((
            Frame::data(Bytes::from(bytes)),
            (file, remaining - count as u64),
        )))
    });
    response
        .body(StreamBody::new(stream).boxed_unsync())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::byte_range;

    #[test]
    fn http_seek_ranges() {
        assert_eq!(byte_range("bytes=0-0", 10), Some((0, 0)));
        assert_eq!(byte_range("bytes=3-", 10), Some((3, 9)));
        assert_eq!(byte_range("bytes=-4", 10), Some((6, 9)));
        assert_eq!(byte_range("bytes=8-20", 10), Some((8, 9)));
        assert_eq!(byte_range("bytes=10-", 10), None);
        assert_eq!(byte_range("bytes=0-1,4-5", 10), None);
        assert_eq!(byte_range("bytes=-0", 10), None);
    }
}
