//! The Wyoming protocol of Rhasspy and Home Assistant (github.com/rhasspy/wyoming): an event is one line of JSON,
//! `{"type", "data"?, "data_length"?, "payload_length"?}`, then `data_length` bytes of JSON merged over `data`, then
//! `payload_length` bytes of payload, PCM for audio. Recognition sends transcribe, audio-start, audio-chunk..., audio-stop
//! and gets transcript; speech sends synthesize and gets audio-start, audio-chunk..., audio-stop. The crate of
//! crates.io (wyoming 0.2) is unstable and leaves the reading and writing to its caller, so these 156 lines are ours.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{json, Map, Value};

/// One event: its type, its data and its payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: String,
    pub data: Value,
    pub payload: Vec<u8>,
}

impl Event {
    pub fn new(kind: &str, data: Value) -> Self {
        Event { kind: kind.into(), data, payload: Vec::new() }
    }
}

/// Writes one event as the Python writer does: the header line, the data apart, then the payload.
pub fn write(w: &mut impl Write, e: &Event) -> std::io::Result<()> {
    let data = match &e.data {
        Value::Object(o) if !o.is_empty() => serde_json::to_vec(o)?,
        _ => Vec::new(),
    };
    let mut header = Map::new();
    header.insert("type".into(), json!(e.kind));
    if !data.is_empty() {
        header.insert("data_length".into(), json!(data.len()));
    }
    if !e.payload.is_empty() {
        header.insert("payload_length".into(), json!(e.payload.len()));
    }
    let mut out = serde_json::to_vec(&header)?;
    out.push(b'\n');
    out.extend_from_slice(&data);
    out.extend_from_slice(&e.payload);
    w.write_all(&out)?;
    w.flush()
}

/// Reads one event; None at the end of the stream before its header.
pub fn read(r: &mut impl BufRead) -> Result<Option<Event>, String> {
    let mut line = String::new();
    if r.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
        return Ok(None);
    }
    let header: Value = serde_json::from_str(&line).map_err(|e| format!("a header that is no JSON: {e}"))?;
    let kind = header["type"].as_str().ok_or("a header without its type")?.to_string();
    let mut data = header.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut take = |key: &str| -> Result<Vec<u8>, String> {
        let mut b = vec![0; header[key].as_u64().unwrap_or(0) as usize];
        r.read_exact(&mut b).map_err(|e| format!("{kind}: its {key} is cut: {e}"))?;
        Ok(b)
    };
    let block = take("data_length")?;
    if !block.is_empty() {
        let over: Map<String, Value> = serde_json::from_slice(&block).map_err(|e| format!("{kind}: its data is no JSON: {e}"))?;
        data.extend(over);
    }
    let payload = take("payload_length")?;
    Ok(Some(Event { kind, data: Value::Object(data), payload }))
}

/// The samples of a chunk sent: 64 ms at 16 kHz.
const CHUNK: usize = 1024;

fn connect(server: &Server) -> Result<(BufReader<TcpStream>, TcpStream), String> {
    let at = |e: std::io::Error| format!("{}: {e}", server.address);
    let addr = std::net::ToSocketAddrs::to_socket_addrs(&server.address).map_err(at)?.next().ok_or_else(|| format!("{}: no address", server.address))?;
    let s = TcpStream::connect_timeout(&addr, server.timeout).map_err(at)?;
    s.set_read_timeout(Some(server.timeout)).map_err(at)?;
    s.set_write_timeout(Some(server.timeout)).map_err(at)?;
    let w = s.try_clone().map_err(at)?;
    Ok((BufReader::new(s), w))
}

/// The next event of the server; its `error` and the end of the stream are errors.
fn next(r: &mut impl BufRead, server: &Server, waiting: &str) -> Result<Event, String> {
    match read(r).map_err(|e| format!("{}: {e}", server.address))? {
        Some(e) if e.kind == "error" => Err(format!("{}: {}", server.address, e.data["text"].as_str().unwrap_or("an error without its text"))),
        Some(e) => Ok(e),
        None => Err(format!("{}: closed while {waiting} was awaited", server.address)),
    }
}

/// Audio at its rate, mono, in [-1, 1].
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub rate: u32,
    pub samples: Vec<f32>,
}

/// Where a server listens and how long Daimo waits for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    /// host:port
    pub address: String,
    pub timeout: Duration,
}

/// The text of `audio` (mono at `rate`), in `language` when one is given.
pub fn transcribe(server: &Server, audio: &Audio, language: Option<&str>) -> Result<String, String> {
    let (mut r, mut w) = connect(server)?;
    let format = json!({"rate": audio.rate, "width": 2, "channels": 1});
    let mut events = vec![Event::new("transcribe", language.map_or(json!({}), |l| json!({"language": l}))), Event::new("audio-start", format.clone())];
    for piece in audio.samples.chunks(CHUNK) {
        let payload = piece.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()).collect();
        events.push(Event { kind: "audio-chunk".into(), data: format.clone(), payload });
    }
    events.push(Event::new("audio-stop", json!({})));
    for e in &events {
        write(&mut w, e).map_err(|e| format!("{}: {e}", server.address))?;
    }
    loop {
        let e = next(&mut r, server, "the transcript")?;
        if e.kind == "transcript" {
            return Ok(e.data["text"].as_str().unwrap_or_default().trim().to_string());
        }
    }
}

/// The speech of `text` in `voice` (the server's first when None).
pub fn synthesize(server: &Server, text: &str, voice: Option<&str>) -> Result<Audio, String> {
    let (mut r, mut w) = connect(server)?;
    let mut data = json!({"text": text});
    if let Some(name) = voice {
        data["voice"] = json!({"name": name});
    }
    write(&mut w, &Event::new("synthesize", data)).map_err(|e| format!("{}: {e}", server.address))?;
    let mut audio = Audio { rate: 0, samples: Vec::new() };
    loop {
        let e = next(&mut r, server, "the audio")?;
        match e.kind.as_str() {
            "audio-start" => {
                let (width, channels) = (e.data["width"].as_u64(), e.data["channels"].as_u64());
                if (width, channels) != (Some(2), Some(1)) {
                    return Err(format!("{}: audio of width {} and {} channels: only 16-bit mono is taken", server.address,
                        width.unwrap_or(0), channels.unwrap_or(0)));
                }
                audio.rate = e.data["rate"].as_u64().ok_or_else(|| format!("{}: audio-start without its rate", server.address))? as u32;
            }
            "audio-chunk" => audio.samples.extend(e.payload.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)),
            "audio-stop" => return Ok(audio),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn bytes(events: &[Event]) -> Vec<u8> {
        let mut b = Vec::new();
        for e in events {
            write(&mut b, e).unwrap();
        }
        b
    }

    #[test]
    fn an_event_is_a_header_line_its_data_and_its_payload() {
        let e = Event { kind: "audio-chunk".into(), data: json!({"rate": 16000, "width": 2, "channels": 1}), payload: vec![1, 2, 3, 4] };
        let b = bytes(&[e.clone()]);
        let line_end = b.iter().position(|&c| c == b'\n').unwrap();
        let header: Value = serde_json::from_slice(&b[..line_end]).unwrap();
        assert_eq!(header["type"], "audio-chunk");
        assert!(header.get("data").is_none(), "the data goes apart, as the Python writer puts it");
        let data_len = header["data_length"].as_u64().unwrap() as usize;
        assert_eq!(header["payload_length"], 4);
        let data: Value = serde_json::from_slice(&b[line_end + 1..line_end + 1 + data_len]).unwrap();
        assert_eq!(data, e.data);
        assert_eq!(&b[line_end + 1 + data_len..], &[1, 2, 3, 4]);
        assert_eq!(read(&mut &b[..]).unwrap(), Some(e), "read gives back what write wrote");
    }

    #[test]
    fn data_in_the_header_is_merged_under_the_data_block() {
        let b = b"{\"type\":\"transcript\",\"data\":{\"text\":\"old\",\"language\":\"ru\"},\"data_length\":14}\n{\"text\":\"new\"}";
        let e = read(&mut &b[..]).unwrap().unwrap();
        assert_eq!(e.data, json!({"text": "new", "language": "ru"}));
        assert_eq!(read(&mut &b"{\"type\":\"describe\"}\n"[..]).unwrap(), Some(Event::new("describe", json!({}))), "no data, no payload");
        assert_eq!(read(&mut &b""[..]).unwrap(), None, "the end of the stream");
        assert!(read(&mut &b"{\"type\":\"audio-chunk\",\"payload_length\":10}\n12"[..]).is_err(), "a cut payload is an error");
        assert!(read(&mut &b"not json\n"[..]).is_err());
    }

    /// A server of one connection on a free port: `answer` reads the events of the client and writes its own.
    fn server(answer: impl FnOnce(&mut BufReader<TcpStream>, &mut TcpStream) + Send + 'static) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut w = s.try_clone().unwrap();
            answer(&mut BufReader::new(s), &mut w);
        });
        Server { address, timeout: Duration::from_secs(5) }
    }

    #[test]
    fn recognition_sends_the_audio_as_16_bit_pcm_and_takes_the_transcript() {
        let (tx, rx) = std::sync::mpsc::channel();
        let s = server(move |r, w| {
            let mut got = Vec::new();
            while let Some(e) = read(r).unwrap() {
                let stop = e.kind == "audio-stop";
                got.push(e);
                if stop {
                    break;
                }
            }
            write(w, &Event::new("transcript", json!({"text": " привет "}))).unwrap();
            tx.send(got).unwrap();
        });
        let audio = Audio { rate: 16000, samples: vec![0.0, 0.5, -1.0, 1.0] };
        assert_eq!(transcribe(&s, &audio, Some("ru")), Ok("привет".into()));
        let got = rx.recv().unwrap();
        let kinds: Vec<&str> = got.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds.first(), Some(&"transcribe"));
        assert_eq!(got[0].data["language"], "ru");
        assert_eq!(kinds[1], "audio-start");
        assert_eq!(got[1].data, json!({"rate": 16000, "width": 2, "channels": 1}));
        assert_eq!(kinds.last(), Some(&"audio-stop"));
        let pcm: Vec<u8> = got.iter().filter(|e| e.kind == "audio-chunk").flat_map(|e| e.payload.clone()).collect();
        let samples: Vec<i16> = pcm.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        assert_eq!(samples, [0, 16384, -32767, 32767], "little-endian, clipped to the range of i16");
    }

    #[test]
    fn speech_takes_the_chunks_between_start_and_stop() {
        let s = server(|r, w| {
            let e = read(r).unwrap().unwrap();
            assert_eq!(e.kind, "synthesize");
            assert_eq!(e.data, json!({"text": "Привет", "voice": {"name": "ru_RU-irina"}}));
            let pcm = |v: &[i16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
            let f = json!({"rate": 22050, "width": 2, "channels": 1});
            write(w, &Event::new("audio-start", f.clone())).unwrap();
            write(w, &Event { kind: "audio-chunk".into(), data: f.clone(), payload: pcm(&[0, 16384]) }).unwrap();
            write(w, &Event { kind: "audio-chunk".into(), data: f, payload: pcm(&[-16384]) }).unwrap();
            write(w, &Event::new("audio-stop", json!({}))).unwrap();
        });
        assert_eq!(synthesize(&s, "Привет", Some("ru_RU-irina")), Ok(Audio { rate: 22050, samples: vec![0.0, 0.5, -0.5] }));
    }

    #[test]
    fn a_server_that_fails_is_an_error_that_says_why() {
        let s = server(|r, w| {
            read(r).unwrap();
            write(w, &Event::new("error", json!({"text": "no such voice"}))).unwrap();
        });
        assert!(synthesize(&s, "x", Some("nobody")).unwrap_err().contains("no such voice"));
        let s = server(|r, w| {
            read(r).unwrap();
            write(w, &Event::new("audio-start", json!({"rate": 22050, "width": 4, "channels": 1}))).unwrap();
        });
        assert!(synthesize(&s, "x", None).unwrap_err().contains("width 4"), "only 16-bit mono is taken");
        let s = server(|r, _| {
            read(r).unwrap();
        });
        assert!(synthesize(&s, "x", None).is_err(), "closed before the audio ended");
        let nobody = Server { address: "127.0.0.1:1".into(), timeout: Duration::from_millis(300) };
        assert!(transcribe(&nobody, &Audio { rate: 16000, samples: vec![0.0] }, None).unwrap_err().contains("127.0.0.1:1"));
    }
}
