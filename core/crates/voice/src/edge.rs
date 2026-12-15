//! Microsoft's online speech service, the protocol of edge-tts 7.3.1 (edge_tts/communicate.py): one WebSocket per
//! request, a speech.config message, the SSML, then binary audio messages until turn.end.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, Message};

use crate::drm::{sec_ms_gec, TRUSTED_CLIENT_TOKEN};

const WSS: &str = "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1";
const CHROMIUM_FULL: &str = "143.0.3650.75";
const CHROMIUM_MAJOR: &str = "143";

#[derive(Debug, thiserror::Error)]
pub enum TtsError {
    /// The service at times answers with nothing at all; the same request a moment later goes through.
    #[error("the service sent no audio")]
    NoAudio,
    #[error("websocket: {0}")]
    Socket(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("unexpected answer: {0}")]
    Protocol(String),
    #[error("no answer within {0:?}")]
    Timeout(Duration),
}

/// One request: what to say, in which voice, how fast (+0 % is the voice's own speed).
#[derive(Debug, Clone)]
pub struct Request {
    pub text: String,
    pub voice: String,
    pub rate_percent: i32,
}

/// The XML of the request. The text is escaped; control characters the service rejects become spaces.
pub fn ssml(req: &Request) -> String {
    let text: String = req
        .text
        .chars()
        .map(|c| if matches!(c as u32, 0..=8 | 11..=12 | 14..=31) { ' ' } else { c })
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='{}'>\
         <prosody pitch='+0Hz' rate='{:+}%' volume='+0%'>{}</prosody></voice></speak>",
        req.voice, req.rate_percent, text
    )
}

fn js_date() -> String {
    chrono::Utc::now().format("%a %b %d %Y %H:%M:%S GMT+0000 (Coordinated Universal Time)").to_string()
}

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Sends the request and passes the mp3 chunks on as they arrive. The channel closes after the last one; an error is
/// its last item. `timeout`: for the first chunk and between chunks.
pub fn stream(req: Request, timeout: Duration) -> mpsc::Receiver<Result<Vec<u8>, TtsError>> {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        if let Err(e) = run(&req, &tx, timeout).await {
            let _ = tx.send(Err(e)).await;
        }
    });
    rx
}

async fn run(req: &Request, tx: &mpsc::Sender<Result<Vec<u8>, TtsError>>, timeout: Duration) -> Result<(), TtsError> {
    let ws = connect(timeout).await?;
    speak(ws, req, tx, timeout).await
}

pub type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The connection to the service, ready for one request.
pub async fn connect(timeout: Duration) -> Result<Socket, TtsError> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
    let url = format!(
        "{WSS}?TrustedClientToken={TRUSTED_CLIENT_TOKEN}&ConnectionId={}&Sec-MS-GEC={}&Sec-MS-GEC-Version=2-{CHROMIUM_FULL}",
        id(),
        sec_ms_gec(now)
    );
    let mut request = url.into_client_request()?;
    let h = request.headers_mut();
    let ua = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{CHROMIUM_MAJOR}.0.0.0 \
         Safari/537.36 Edg/{CHROMIUM_MAJOR}.0.0.0"
    );
    for (k, v) in [
        ("Pragma", "no-cache".to_string()),
        ("Cache-Control", "no-cache".to_string()),
        ("Origin", "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold".to_string()),
        ("User-Agent", ua),
        ("Accept-Encoding", "gzip, deflate, br, zstd".to_string()),
        ("Accept-Language", "en-US,en;q=0.9".to_string()),
        ("Cookie", format!("muid={};", id().to_uppercase())),
    ] {
        h.insert(k, HeaderValue::from_str(&v).map_err(|e| TtsError::Protocol(e.to_string()))?);
    }
    let (ws, _) = tokio::time::timeout(timeout, tokio_tungstenite::connect_async(request))
        .await
        .map_err(|_| TtsError::Timeout(timeout))?
        .map_err(|e| TtsError::Protocol(format!("connect: {e}")))?;
    Ok(ws)
}

/// One request over a connection from [`connect`]; the mp3 chunks go to `tx` as they arrive.
pub async fn speak(
    mut ws: Socket,
    req: &Request,
    tx: &mpsc::Sender<Result<Vec<u8>, TtsError>>,
    timeout: Duration,
) -> Result<(), TtsError> {
    let date = js_date();
    ws.send(Message::text(format!(
        "X-Timestamp:{date}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n\
         {{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"true\",\
         \"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}\r\n"
    )))
    .await?;
    ws.send(Message::text(format!(
        "X-RequestId:{}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{date}Z\r\nPath:ssml\r\n\r\n{}",
        id(),
        ssml(req)
    )))
    .await?;

    let mut got_audio = false;
    loop {
        let msg = match tokio::time::timeout(timeout, ws.next()).await {
            Err(_) => return Err(TtsError::Timeout(timeout)),
            Ok(None) => break,
            Ok(Some(m)) => m?,
        };
        match msg {
            Message::Text(t) => {
                if header(t.as_bytes(), "Path") == Some("turn.end") {
                    break;
                }
            }
            Message::Binary(b) => {
                if b.len() < 2 {
                    return Err(TtsError::Protocol("a binary message without its header length".into()));
                }
                let n = u16::from_be_bytes([b[0], b[1]]) as usize;
                if n + 2 > b.len() {
                    return Err(TtsError::Protocol("a header longer than its message".into()));
                }
                let (head, data) = (&b[2..2 + n], &b[2 + n..]);
                if header(head, "Path") != Some("audio") {
                    return Err(TtsError::Protocol("a binary message that is not audio".into()));
                }
                if !data.is_empty() {
                    got_audio = true;
                    if tx.send(Ok(data.to_vec())).await.is_err() {
                        return Ok(()); // nobody listens any more: the speech was cut
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    let _ = ws.close(None).await;
    if got_audio {
        Ok(())
    } else {
        Err(TtsError::NoAudio)
    }
}

/// The value of one header line in a message's head ("Path:audio\r\n...").
fn header<'a>(head: &'a [u8], name: &str) -> Option<&'a str> {
    let head = std::str::from_utf8(head).ok()?;
    let head = head.split("\r\n\r\n").next()?;
    head.split("\r\n").find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_escaped_and_the_rate_signed() {
        let s =
            ssml(&Request { text: "a < b & c\u{7}".into(), voice: "ru-RU-SvetlanaNeural".into(), rate_percent: 100 });
        assert!(s.contains("a &lt; b &amp; c "));
        assert!(s.contains("rate='+100%'"));
        let s = ssml(&Request { text: "x".into(), voice: "v".into(), rate_percent: -20 });
        assert!(s.contains("rate='-20%'"));
    }

    #[test]
    fn headers_are_read_from_the_head_only() {
        assert_eq!(header(b"X-RequestId:1\r\nPath:audio\r\n\r\nPath:no", "Path"), Some("audio"));
        assert_eq!(header(b"Path:turn.end\r\n\r\n{}", "Path"), Some("turn.end"));
        assert_eq!(header(b"Content-Type:x", "Path"), None);
    }

    /// Talks to the real service: `cargo test -p voice -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn the_service_answers_with_mp3() {
        let t0 = std::time::Instant::now();
        let mut rx = stream(
            Request {
                text: "Проверь размерность после reshape.".into(),
                voice: "ru-RU-SvetlanaNeural".into(),
                rate_percent: 100,
            },
            Duration::from_secs(10),
        );
        let first = rx.recv().await.expect("an answer").expect("audio");
        let t_first = t0.elapsed();
        let mut total = first.len();
        while let Some(c) = rx.recv().await {
            total += c.expect("audio").len();
        }
        eprintln!("first chunk after {t_first:?}, {total} bytes in {:?}", t0.elapsed());
        assert!(total > 4000);
    }
}
