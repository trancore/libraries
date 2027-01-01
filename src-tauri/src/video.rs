use crate::library::{error, AppResult};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use futures_util::stream;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

const CHUNK_SIZE: u64 = 128 * 1024;
type Leases = Arc<Mutex<HashMap<String, Arc<Lease>>>>;

struct Lease {
    epoch: u32,
    file: Mutex<File>,
    length: u64,
    mime: &'static str,
    closed: AtomicBool,
}

#[derive(Default)]
pub struct VideoServer {
    port: Mutex<Option<u16>>,
    leases: Leases,
}

impl VideoServer {
    fn port(&self) -> io::Result<u16> {
        let mut current_port = self.port.lock().unwrap();
        if let Some(port) = *current_port {
            return Ok(port);
        }
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let router = Router::new()
            .route("/video/{token}", get(serve))
            .with_state(self.leases.clone());
        tauri::async_runtime::spawn(async move {
            if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
                let _ = axum::serve(listener, router).await;
            }
        });
        *current_port = Some(port);
        Ok(port)
    }

    pub fn open(&self, epoch: u32, file: File, mime: &'static str) -> AppResult<String> {
        let port = self.port().map_err(error)?;
        let length = file.metadata().map_err(error)?.len();
        let mut random = [0; 32];
        getrandom::fill(&mut random).map_err(error)?;
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let url = format!("http://127.0.0.1:{port}/video/{token}");
        let mut leases = self.leases.lock().unwrap();
        leases.insert(
            token,
            Arc::new(Lease {
                epoch,
                file: Mutex::new(file),
                length,
                mime,
                closed: AtomicBool::new(false),
            }),
        );
        Ok(url)
    }

    pub fn close(&self, url: &str) {
        let Some(port) = *self.port.lock().unwrap() else {
            return;
        };
        let prefix = format!("http://127.0.0.1:{port}/video/");
        if let Some(token) = url.strip_prefix(&prefix) {
            if let Some(lease) = self.leases.lock().unwrap().remove(token) {
                lease.closed.store(true, Ordering::Release);
            }
        }
    }

    pub fn revoke_other_roots(&self, epoch: u32) {
        self.leases.lock().unwrap().retain(|_, lease| {
            if lease.epoch == epoch {
                true
            } else {
                lease.closed.store(true, Ordering::Release);
                false
            }
        });
    }

    pub fn clear(&self) {
        for (_, lease) in self.leases.lock().unwrap().drain() {
            lease.closed.store(true, Ordering::Release);
        }
    }
}

async fn serve(
    State(leases): State<Leases>,
    Path(token): Path<String>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let lease = leases.lock().unwrap().get(&token).cloned();
    let Some(lease) = lease else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let length = lease.length;
    let (status, start, end) = if let Some(range) = headers.get(header::RANGE) {
        let Some((start, end)) = range
            .to_str()
            .ok()
            .and_then(|range| byte_range(range, length))
        else {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{length}"))
                .body(Body::empty())
                .unwrap();
        };
        (StatusCode::PARTIAL_CONTENT, start, end)
    } else {
        (StatusCode::OK, 0, length)
    };
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, lease.mime)
        .header(header::CONTENT_LENGTH, end - start)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{length}", end - 1),
        );
    }
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from_stream(stream::try_unfold(
            (lease, start),
            move |(lease, offset)| async move {
                if offset == end {
                    return Ok(None);
                }
                let reader = lease.clone();
                let size = (end - offset).min(CHUNK_SIZE) as usize;
                let bytes = tokio::task::spawn_blocking(move || {
                    if reader.closed.load(Ordering::Acquire) {
                        return Err(io::Error::new(
                            io::ErrorKind::Interrupted,
                            "video preview closed",
                        ));
                    }
                    let mut file = reader.file.lock().unwrap();
                    file.seek(SeekFrom::Start(offset))?;
                    let mut bytes = vec![0; size];
                    file.read_exact(&mut bytes)?;
                    Ok(bytes)
                })
                .await
                .map_err(io::Error::other)??;
                Ok::<_, io::Error>(Some((bytes, (lease, offset + size as u64))))
            },
        ))
    };
    response.body(body).unwrap()
}

// The end offset is exclusive, including for a suffix or open-ended range.
fn byte_range(header: &str, length: u64) -> Option<(u64, u64)> {
    if length == 0 {
        return None;
    }
    let (first, last) = header.strip_prefix("bytes=")?.split_once('-')?;
    if first.is_empty() {
        let suffix: u64 = last.parse().ok()?;
        return (suffix > 0).then(|| (length.saturating_sub(suffix), length));
    }
    let first: u64 = first.parse().ok()?;
    let end = if last.is_empty() {
        length
    } else {
        last.parse::<u64>().ok()?.saturating_add(1).min(length)
    };
    (first < end).then_some((first, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_a_range_and_revokes_only_the_requested_preview() {
        tauri::async_runtime::block_on(async {
            let leases = Leases::default();
            let mut file = tempfile::tempfile().unwrap();
            std::io::Write::write_all(&mut file, b"0123456789").unwrap();
            let server = VideoServer {
                port: Mutex::new(Some(1234)),
                leases: leases.clone(),
            };
            let old = server
                .open(1, file.try_clone().unwrap(), "video/mp4")
                .unwrap();
            let new = server.open(2, file, "video/mp4").unwrap();
            server.revoke_other_roots(2);

            let mut headers = HeaderMap::new();
            headers.insert(header::RANGE, "bytes=2-4".parse().unwrap());
            let response = serve(
                State(leases.clone()),
                Path(new.rsplit('/').next().unwrap().to_owned()),
                Method::GET,
                headers,
            )
            .await;
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-4/10");
            assert_eq!(
                axum::body::to_bytes(response.into_body(), 10)
                    .await
                    .unwrap()
                    .as_ref(),
                b"234"
            );

            server.close(&new);
            for url in [old, new] {
                let response = serve(
                    State(leases.clone()),
                    Path(url.rsplit('/').next().unwrap().to_owned()),
                    Method::GET,
                    HeaderMap::new(),
                )
                .await;
                assert_eq!(response.status(), StatusCode::NOT_FOUND);
            }
        });
    }

    #[test]
    fn supports_single_byte_ranges_for_media() {
        assert_eq!(byte_range("bytes=0-1", 20), Some((0, 2)));
        assert_eq!(byte_range("bytes=5-", 20), Some((5, 20)));
        assert_eq!(byte_range("bytes=-4", 20), Some((16, 20)));
        assert_eq!(byte_range("bytes=15-99", 20), Some((15, 20)));
        assert_eq!(byte_range("bytes=20-", 20), None);
        assert_eq!(byte_range("bytes=8-3", 20), None);
        assert_eq!(byte_range("bytes=0-1,4-5", 20), None);
    }
}
