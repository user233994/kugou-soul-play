//! Bounded HTTP input. Resume interrupted bodies at the exact delivered-byte offset;
//! never splice unchecked responses or mistake a partial response for the whole song.
use reqwest::{header, Client, Response, StatusCode};
use std::{future::Future, io::{self, Read, Seek, SeekFrom}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};
use symphonia::core::io::MediaSource;
use tokio::runtime::Runtime;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RECOVERIES: usize = 3;
fn error(message: impl ToString) -> io::Error { io::Error::other(message.to_string()) }
fn invalid(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData,message) }
fn cancelled() -> io::Error { io::Error::new(io::ErrorKind::ConnectionAborted,"Audio input cancelled") }
async fn wait_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) { tokio::time::sleep(Duration::from_millis(50)).await; }
}
fn network<T>(runtime: &Runtime, cancel: &AtomicBool, timeout: Duration, label: &str,
    operation: impl Future<Output=Result<T,reqwest::Error>>) -> io::Result<T> {
    if cancel.load(Ordering::Acquire) { return Err(cancelled()); }
    runtime.block_on(async {
        tokio::select! {
            _ = wait_cancel(cancel) => Err(cancelled()),
            result = tokio::time::timeout(timeout,operation) => match result {
                Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut,format!("{label} timed out"))),
                Ok(Err(_)) => Err(error(format!("{label} interrupted"))), // Never expose signed URLs.
                Ok(Ok(value)) => Ok(value),
            }
        }
    })
}
fn validator(response: &Response) -> Option<String> {
    response.headers().get(header::ETAG).and_then(|h|h.to_str().ok()).filter(|v|!v.starts_with("W/"))
        .or_else(||response.headers().get(header::LAST_MODIFIED).and_then(|h|h.to_str().ok())).map(str::to_owned)
}
struct State {
    runtime: Runtime,
    client: Client,
    url: String,
    response: Response,
    pending: Vec<u8>,
    cursor: usize,
    position: u64,
    length: Option<u64>,
    seekable: bool,
    validator: Option<String>,
    cancel: Arc<AtomicBool>,
    read_timeout: Duration,
    recoveries: usize,
}
pub struct HttpMediaSource { state: Mutex<State> }
impl HttpMediaSource {
    pub fn open(url: &str) -> io::Result<Self> { Self::open_cancellable(url,Arc::new(AtomicBool::new(false))) }
    pub fn open_cancellable(url: &str, cancel: Arc<AtomicBool>) -> io::Result<Self> {
        let parsed=reqwest::Url::parse(url).map_err(|_|error("Invalid audio URL"))?;
        if !matches!(parsed.scheme(),"http"|"https") { return Err(error("Unsupported audio URL scheme")); }
        let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let client=Client::builder().connect_timeout(Duration::from_secs(10)).build().map_err(|_|error("Cannot initialize HTTP client"))?;
        let response=network(&runtime,&cancel,CONNECT_TIMEOUT,"Audio connection",
            client.get(url).header(header::RANGE,"bytes=0-").header(header::ACCEPT_ENCODING,"identity").send())?;
        let (seekable,length)=validate_response(&response,0)?;
        let validator=validator(&response);
        Ok(Self { state:Mutex::new(State {runtime,client,url:url.into(),response,pending:Vec::new(),cursor:0,
            position:0,length,seekable,validator,cancel,read_timeout:READ_TIMEOUT,recoveries:0}) })
    }
}
fn validate_response(response: &Response, offset: u64) -> io::Result<(bool,Option<u64>)> {
    if response.status()==StatusCode::PARTIAL_CONTENT {
        let range=response.headers().get(header::CONTENT_RANGE).and_then(|h|h.to_str().ok()).ok_or_else(||invalid("Missing Content-Range"))?;
        let (span,total)=range.strip_prefix("bytes ").and_then(|r|r.split_once('/')).ok_or_else(||invalid("Invalid Content-Range"))?;
        let (first,last)=span.split_once('-').ok_or_else(||invalid("Invalid range bounds"))?;
        let first=first.parse::<u64>().map_err(|_|invalid("Invalid range start"))?;
        let last=last.parse::<u64>().map_err(|_|invalid("Invalid range end"))?;
        let length=if total=="*"{None}else{Some(total.parse::<u64>().map_err(|_|invalid("Invalid resource length"))?)};
        if first!=offset || last<first || length.is_some_and(|n|last>=n) || last.checked_sub(first).and_then(|n|n.checked_add(1)).is_none() {
            return Err(invalid("Server returned a mismatched byte range"));
        }
        if response.content_length().is_some_and(|n|n!=last-first+1) { return Err(invalid("Range and Content-Length disagree")); }
        Ok((true,length))
    } else if response.status()==StatusCode::OK && offset==0 { Ok((false,response.content_length())) }
    else if response.status().is_server_error() || matches!(response.status(),StatusCode::REQUEST_TIMEOUT|StatusCode::TOO_MANY_REQUESTS) {
        Err(error(format!("Audio HTTP status {}",response.status().as_u16())))
    } else { Err(invalid(&format!("Audio HTTP status {} (verified range required)",response.status().as_u16()))) }
}
impl State {
    fn response_at(&self, target: u64) -> io::Result<Response> {
        let mut request=self.client.get(&self.url).header(header::RANGE,format!("bytes={target}-")).header(header::ACCEPT_ENCODING,"identity");
        if let Some(value)=&self.validator { request=request.header(header::IF_RANGE,value); }
        let response=network(&self.runtime,&self.cancel,CONNECT_TIMEOUT,"Audio resume request",request.send())?;
        let (_,length)=validate_response(&response,target)?;
        if self.validator.as_ref().is_some_and(|old|Some(old)!=validator(&response).as_ref()) {
            return Err(invalid("Audio resource changed during playback"));
        }
        if length!=self.length { return Err(invalid("Audio resource length changed during playback")); }
        Ok(response)
    }
    fn recover(&mut self, reason: io::Error) -> io::Result<()> {
        let mut reason=reason;
        loop {
            if self.cancel.load(Ordering::Acquire) || reason.kind()==io::ErrorKind::ConnectionAborted { return Err(cancelled()); }
            if reason.kind()==io::ErrorKind::InvalidData { return Err(reason); }
            if self.recoveries>=MAX_RECOVERIES {
                return Err(error(format!("Audio network recovery failed after {MAX_RECOVERIES} attempts at byte {}: {reason}",self.position)));
            }
            self.recoveries+=1;
            eprintln!("[Soul HTTP] recovery attempt={} offset={} reason={}",self.recoveries,self.position,reason);
            for _ in 0..self.recoveries*2 {
                if self.cancel.load(Ordering::Acquire) { return Err(cancelled()); }
                std::thread::sleep(Duration::from_millis(50));
            }
            match self.response_at(self.position) {
                Ok(response) => { self.response=response;return Ok(()); }
                Err(e) => reason=e,
            }
        }
    }
}
impl Read for HttpMediaSource {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty(){return Ok(0);}
        let s=self.state.get_mut().map_err(error)?;
        if s.cancel.load(Ordering::Acquire){return Err(cancelled());}
        if s.length==Some(s.position){return Ok(0);}
        while s.cursor==s.pending.len() {
            let result=network(&s.runtime,&s.cancel,s.read_timeout,"Audio body read",s.response.chunk());
            match result {
                Ok(Some(chunk)) if !chunk.is_empty() => {
                    if chunk.len()>4*1024*1024 {return Err(invalid("HTTP audio chunk exceeds safety limit"));}
                    if s.length.is_some_and(|length|chunk.len() as u64>length-s.position) {return Err(invalid("Audio body exceeds resource length"));}
                    s.pending=chunk.to_vec();s.cursor=0;
                }
                Ok(Some(_)) => continue,
                Ok(None) if s.length.is_none_or(|length|s.position==length) => return Ok(0),
                Ok(None) => s.recover(error("HTTP body ended before the end of the song"))?,
                Err(e) => s.recover(e)?,
            }
        }
        let n=output.len().min(s.pending.len()-s.cursor);
        output[..n].copy_from_slice(&s.pending[s.cursor..s.cursor+n]);
        s.cursor+=n;s.position+=n as u64;
        if s.recoveries>0 {eprintln!("[Soul HTTP] resumed offset={}",s.position);s.recoveries=0;}
        Ok(n)
    }
}
impl Seek for HttpMediaSource {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let s=self.state.get_mut().map_err(error)?;
        let target=match from {
            SeekFrom::Start(n)=>i128::from(n),
            SeekFrom::Current(n)=>i128::from(s.position)+i128::from(n),
            SeekFrom::End(n)=>i128::from(s.length.ok_or_else(||error("Unknown stream length"))?)+i128::from(n),
        };
        let target=u64::try_from(target).map_err(|_|error("Invalid seek position"))?;
        if target==s.position{return Ok(target);}
        if !s.seekable{return Err(io::Error::new(io::ErrorKind::Unsupported,"Server does not support byte-range seeking"));}
        if s.length.is_some_and(|n|target>n){return Err(error("Seek exceeds stream length"));}
        if s.length!=Some(target){s.response=s.response_at(target)?;}
        s.position=target;s.pending.clear();s.cursor=0;s.recoveries=0;Ok(target)
    }
}
impl MediaSource for HttpMediaSource {
    fn is_seekable(&self)->bool{self.state.lock().map(|s|s.seekable).unwrap_or(false)}
    fn byte_len(&self)->Option<u64>{self.state.lock().ok().and_then(|s|s.length)}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{BufRead, BufReader, Write}, net::TcpListener, sync::{Arc, atomic::{AtomicBool, Ordering}}, thread};
    fn request(socket: &mut std::net::TcpStream) -> String {
        let mut reader = BufReader::new(socket);
        let mut request=String::new();
        loop { let mut line=String::new(); reader.read_line(&mut line).unwrap(); if line=="\r\n" || line.is_empty() { break; } request.push_str(&line); }
        request
    }
    #[test]
    fn reads_before_full_response_arrives() {
        let listener=TcpListener::bind("127.0.0.1:0").unwrap(); let url=format!("http://{}/song.wav",listener.local_addr().unwrap());
        let (release_tx,release_rx)=std::sync::mpsc::channel();
        let server=thread::spawn(move || {
            let (mut socket,_)=listener.accept().unwrap(); request(&mut socket);
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\n").unwrap();
            socket.write_all(&[7u8;4096]).unwrap(); socket.flush().unwrap();
            // The test can only release this after read() returned: catches whole-file buffering.
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let mut source=HttpMediaSource::open(&url).unwrap();
        let mut out=[0u8;128]; assert_eq!(source.read(&mut out).unwrap(),128); assert_eq!(out,[7;128]);
        assert!(!source.is_seekable()); assert!(source.seek(SeekFrom::Start(0)).is_err());
        release_tx.send(()).unwrap();server.join().unwrap();
    }
    #[test]
    fn range_seek_is_validated_and_eof_does_not_reuse_old_body() {
        let listener=TcpListener::bind("127.0.0.1:0").unwrap(); let url=format!("http://{}/audio",listener.local_addr().unwrap());
        let server=thread::spawn(move || {
            for offset in [0,5] {
                let (mut socket,_)=listener.accept().unwrap();let headers=request(&mut socket).to_lowercase();assert!(headers.contains(&format!("range: bytes={offset}-")));
                write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {offset}-9/10\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",10-offset).unwrap();
                socket.write_all(&b"0123456789"[offset..]).unwrap();
            }
        });
        let mut source=HttpMediaSource::open(&url).unwrap();assert!(source.is_seekable());assert_eq!(source.byte_len(),Some(10));
        source.seek(SeekFrom::Start(5)).unwrap();let mut out=[0;3];source.read_exact(&mut out).unwrap();assert_eq!(&out,b"567");
        source.seek(SeekFrom::End(0)).unwrap();assert_eq!(source.read(&mut out).unwrap(),0);server.join().unwrap();
    }
    #[test]
    fn actual_decoder_resamples_while_download_is_incomplete() {
        use soul_playback::AudioSource;
        let mut wav=std::io::Cursor::new(Vec::new());
        { let mut writer=hound::WavWriter::new(&mut wav,hound::WavSpec{channels:2,sample_rate:44100,bits_per_sample:16,sample_format:hound::SampleFormat::Int}).unwrap();
          for i in 0..44100*30 { let sample=((i as f64 * 440.0 * std::f64::consts::TAU /44100.0).sin()*4000.0) as i16;writer.write_sample(sample).unwrap();writer.write_sample(sample).unwrap();}writer.finalize().unwrap(); }
        let bytes=Arc::new(wav.into_inner());let listener=TcpListener::bind("127.0.0.1:0").unwrap();let url=format!("http://{}/tone.wav",listener.local_addr().unwrap());
        let release=Arc::new(AtomicBool::new(false));let release_server=release.clone();
        let server=thread::spawn(move || {
            let mut workers=Vec::new();
            // LocalAudioSource probes once and opens a separate background decoder input.
            for _ in 0..2 {
                let (mut socket,_)=listener.accept().unwrap();let bytes=bytes.clone();let release=release_server.clone();
                workers.push(thread::spawn(move || {
                    request(&mut socket);write!(socket,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len()).unwrap();
                    let _=socket.write_all(&bytes[..262144]);let start=std::time::Instant::now();
                    while !release.load(Ordering::Relaxed) && start.elapsed()<Duration::from_secs(8) {thread::sleep(Duration::from_millis(10));}
                    let _=socket.write_all(&bytes[262144..]);
                }));
            }
            for worker in workers {worker.join().unwrap();}
        });
        let mut source=super::super::local::LocalAudioSource::new(&url,48000).unwrap();
        let start=std::time::Instant::now();while !source.is_ready() && start.elapsed()<Duration::from_secs(5){thread::sleep(Duration::from_millis(10));}
        let ready=source.is_ready();let mut output=[0f32;2048];let n=source.read_samples(&mut output).unwrap();
        release.store(true,Ordering::Relaxed);server.join().unwrap();
        assert!(ready,"Decoder must be ready before the rest of the song is sent");assert!(n>0);assert!(output.iter().any(|v|v.abs()>0.01));
        assert_eq!(source.source_sample_rate(),44100);assert_eq!(source.sample_rate(),48000);assert!(source.needs_resampling());
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use std::{io::{BufRead, BufReader, Write}, net::TcpListener, thread};
    fn headers(socket: &mut std::net::TcpStream) -> String {
        socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut reader=BufReader::new(socket);let mut result=String::new();
        loop {let mut line=String::new();reader.read_line(&mut line).unwrap();if line=="\r\n"||line.is_empty(){break;}result.push_str(&line);}
        result.to_lowercase()
    }
    fn interrupted_transfer(short_range: bool) {
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let url=format!("http://{}/audio",listener.local_addr().unwrap());
        let data:Vec<u8>=(0..16384).map(|i|(i%251) as u8).collect();let sent=data.clone();
        let server=thread::spawn(move || {
            for offset in [0,4096] {
                let (mut socket,_)=listener.accept().unwrap();let request=headers(&mut socket);
                assert!(request.contains(&format!("range: bytes={offset}-")));
                let last=if offset==0 && short_range {4095}else{sent.len()-1};
                write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {offset}-{last}/{}\r\nContent-Length: {}\r\nETag: \"stable\"\r\nConnection: close\r\n\r\n",sent.len(),last+1-offset).unwrap();
                let end=if offset==0{4096}else{sent.len()};socket.write_all(&sent[offset..end]).unwrap();socket.flush().unwrap();
            }
        });
        let mut source=HttpMediaSource::open(&url).unwrap();let mut actual=Vec::new();
        source.read_to_end(&mut actual).expect("Interrupted response must resume, not freeze playback");
        assert_eq!(actual,data,"Resume must not skip or duplicate encoded audio bytes");server.join().unwrap();
    }
    #[test]fn resumes_truncated_response_at_exact_byte_offset(){interrupted_transfer(false);}
    #[test]fn short_partial_response_is_not_the_end_of_the_song(){interrupted_transfer(true);}
    fn reject_bad_resume(kind: &str) {
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let url=format!("http://{}/audio",listener.local_addr().unwrap());
        let kind=kind.to_owned();
        let server=thread::spawn(move || {
            let (mut first,_)=listener.accept().unwrap();headers(&mut first);
            write!(first,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\nETag: \"stable\"\r\nConnection: close\r\n\r\n0123").unwrap();drop(first);
            let (mut second,_)=listener.accept().unwrap();let request=headers(&mut second);
            assert!(request.contains("range: bytes=4-"));assert!(request.contains("if-range: \"stable\""));
            let response=match kind.as_str() {
                "offset"=>"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-9/10\r\nContent-Length: 5\r\nETag: \"stable\"\r\n\r\n56789",
                "etag"=>"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-9/10\r\nContent-Length: 6\r\nETag: \"changed\"\r\n\r\n456789",
                "length"=>"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-10/11\r\nContent-Length: 7\r\nETag: \"stable\"\r\n\r\n456789x",
                _=>"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nETag: \"stable\"\r\n\r\n0123456789",
            };second.write_all(response.as_bytes()).unwrap();
        });
        let mut source=HttpMediaSource::open(&url).unwrap();let mut bytes=Vec::new();
        assert_eq!(source.read_to_end(&mut bytes).unwrap_err().kind(),io::ErrorKind::InvalidData);
        assert_eq!(bytes,b"0123");server.join().unwrap();
    }
    #[test]fn refuses_wrong_range_offset(){reject_bad_resume("offset");}
    #[test]fn refuses_changed_resource_validator(){reject_bad_resume("etag");}
    #[test]fn refuses_changed_resource_length(){reject_bad_resume("length");}
    #[test]fn refuses_ignored_range_instead_of_restarting_the_song(){reject_bad_resume("ignored");}
    #[test]fn recovers_a_stalled_body_without_waiting_for_socket_close(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let url=format!("http://{}/audio",listener.local_addr().unwrap());
        let server=thread::spawn(move || {
            let (mut first,_)=listener.accept().unwrap();headers(&mut first);
            write!(first,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\nETag: \"stable\"\r\n\r\n0123").unwrap();first.flush().unwrap();
            // Keep the first body open indefinitely until the timeout causes a second request.
            let (mut second,_)=listener.accept().unwrap();assert!(headers(&mut second).contains("range: bytes=4-"));
            write!(second,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-9/10\r\nContent-Length: 6\r\nETag: \"stable\"\r\n\r\n456789").unwrap();
        });
        let mut source=HttpMediaSource::open(&url).unwrap();source.state.get_mut().unwrap().read_timeout=Duration::from_millis(60);
        let mut bytes=Vec::new();source.read_to_end(&mut bytes).unwrap();assert_eq!(bytes,b"0123456789");server.join().unwrap();
    }
    #[test]fn retry_budget_is_not_reset_by_empty_successful_headers(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let url=format!("http://{}/audio",listener.local_addr().unwrap());
        let server=thread::spawn(move || {
            for _ in 0..=MAX_RECOVERIES {
                let (mut socket,_)=listener.accept().unwrap();headers(&mut socket);
                write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\nConnection: close\r\n\r\n").unwrap();
            }
        });
        let mut source=HttpMediaSource::open(&url).unwrap();let err=source.read_to_end(&mut Vec::new()).unwrap_err();
        assert!(err.to_string().contains("after 3 attempts"));server.join().unwrap();
    }
    #[test]fn cancellation_interrupts_pending_network_read_promptly(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let url=format!("http://{}/audio",listener.local_addr().unwrap());
        let cancel=Arc::new(AtomicBool::new(false));let stop=cancel.clone();
        let server=thread::spawn(move || {
            let (mut socket,_)=listener.accept().unwrap();headers(&mut socket);
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n").unwrap();socket.flush().unwrap();
            thread::sleep(Duration::from_millis(80));stop.store(true,Ordering::Release);thread::sleep(Duration::from_millis(200));
        });
        let mut source=HttpMediaSource::open_cancellable(&url,cancel).unwrap();let start=std::time::Instant::now();
        assert_eq!(source.read_to_end(&mut Vec::new()).unwrap_err().kind(),io::ErrorKind::ConnectionAborted);
        assert!(start.elapsed()<Duration::from_millis(500));server.join().unwrap();
    }

}
