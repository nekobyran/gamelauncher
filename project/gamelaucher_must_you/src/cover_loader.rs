//! Native cover download, decode and BoxFit.cover preview preparation.
//!
//! The source page loads VNDB CDN covers with a browser-like Referer and
//! User-Agent, shows a placeholder while decoding, and keeps the placeholder
//! when a request or decode fails. Decoding and resampling happen on workers.

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use image::RgbaImage;
use url::Url;

#[cfg(all(feature = "flutter-skia", any(windows, target_os = "android")))]
mod catalog_jpeg;

const WORKERS: usize = 4;
const MAX_DOWNLOAD_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LOCAL_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PREVIEW_PIXELS: u32 = 2048;
const VNDB_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; rv:109.0) Gecko/20100101 Firefox/119.0";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverPreview {
    pub width: u16,
    pub height: u16,
    pub rgba: Arc<[u8]>,
}

enum CoverState {
    Pending,
    Ready(Arc<RgbaImage>),
    Failed,
}

enum CoverResult {
    Ready(String, Arc<RgbaImage>),
    Failed(String),
}

enum CoverJob {
    Remote(String),
    #[cfg(all(feature = "flutter-skia", any(windows, target_os = "android")))]
    Catalog {
        key: String,
        url: String,
        width: u16,
        height: u16,
    },
    Local(String),
}

type Fetcher = dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync;

pub struct CoverLoader {
    states: Arc<Mutex<HashMap<String, CoverState>>>,
    previews: Arc<Mutex<HashMap<(String, u16, u16), CoverPreview>>>,
    jobs: Option<Sender<CoverJob>>,
    results: Receiver<CoverResult>,
}

impl Default for CoverLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl CoverLoader {
    pub fn new() -> Self {
        Self::with_fetcher(fetch_cover)
    }

    pub fn with_fetcher<F>(fetcher: F) -> Self
    where
        F: Fn(&str) -> Result<Vec<u8>, String> + Send + Sync + 'static,
    {
        let fetcher: Arc<Fetcher> = Arc::new(fetcher);
        let states = Arc::new(Mutex::new(HashMap::new()));
        let previews = Arc::new(Mutex::new(HashMap::new()));
        let (jobs, receiver) = mpsc::channel::<CoverJob>();
        let (result_sender, results) = mpsc::channel::<CoverResult>();
        let receiver = Arc::new(Mutex::new(receiver));
        for index in 0..WORKERS {
            let receiver = Arc::clone(&receiver);
            let result_sender = result_sender.clone();
            let fetcher = Arc::clone(&fetcher);
            let _ = thread::Builder::new()
                .name(format!("gamelauncher-cover-{index}"))
                .spawn(move || {
                    loop {
                        let next = {
                            let guard = receiver.lock().unwrap_or_else(|e| e.into_inner());
                            guard.recv()
                        };
                        let Ok(job) = next else {
                            return;
                        };
                        let (key, fetched, dimensions) = match job {
                            CoverJob::Remote(url) => {
                                let key = url.clone();
                                let result = fetcher(&url);
                                (key, result, None::<(u16, u16)>)
                            }
                            #[cfg(all(
                                feature = "flutter-skia",
                                any(windows, target_os = "android")
                            ))]
                            CoverJob::Catalog {
                                key,
                                url,
                                width,
                                height,
                            } => (key, fetcher(&url), Some((width, height))),
                            CoverJob::Local(path) => {
                                let key = local_key(&path);
                                (key, read_local_image(&path), None)
                            }
                        };
                        let fetched =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                let bytes = fetched?;
                                #[cfg(all(
                                    feature = "flutter-skia",
                                    any(windows, target_os = "android")
                                ))]
                                if let Some((width, height)) = dimensions
                                    && matches!(
                                        image::guess_format(&bytes),
                                        Ok(image::ImageFormat::Jpeg)
                                    )
                                {
                                    return catalog_jpeg::decode(&bytes, width, height);
                                }
                                #[cfg(not(all(
                                    feature = "flutter-skia",
                                    any(windows, target_os = "android")
                                )))]
                                let _ = dimensions;
                                decode_cover(&bytes)
                            }))
                            .unwrap_or_else(|_| Err("图片解码线程异常".into()));
                        let message = match fetched {
                            Ok(image) => CoverResult::Ready(key, Arc::new(image)),
                            Err(error) => {
                                if cfg!(debug_assertions) {
                                    eprintln!(
                                        "资源封面加载失败。{}",
                                        error
                                            .split_once("://")
                                            .map_or(error.as_str(), |(prefix, _)| prefix)
                                    );
                                }
                                CoverResult::Failed(key)
                            }
                        };
                        if result_sender.send(message).is_err() {
                            return;
                        }
                    }
                });
        }
        Self {
            states,
            previews,
            jobs: Some(jobs),
            results,
        }
    }

    pub fn request(&self, url: &str) {
        if url.is_empty() {
            return;
        }
        self.enqueue(url, || CoverJob::Remote(url.to_string()));
    }

    fn enqueue(&self, url: &str, make_job: impl FnOnce() -> CoverJob) {
        let mut states = self.states.lock().unwrap_or_else(|e| e.into_inner());
        if states.contains_key(url) {
            return;
        }
        states.insert(url.to_string(), CoverState::Pending);
        let sent = self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(make_job()).is_ok());
        if !sent {
            states.insert(url.to_string(), CoverState::Failed);
        }
    }

    pub fn catalog_preview(
        &self,
        url: &str,
        cache_width: bool,
        width: f32,
        height: f32,
        scale: f64,
    ) -> Option<CoverPreview> {
        #[cfg(all(feature = "flutter-skia", any(windows, target_os = "android")))]
        if cache_width && !url.is_empty() && width > 0.0 && height > 0.0 {
            let pixels = |dimension: f32| {
                (f64::from(dimension) * scale)
                    .ceil()
                    .clamp(1.0, f64::from(MAX_PREVIEW_PIXELS)) as u16
            };
            let (w, h) = (pixels(width), pixels(height));
            let key = format!("catalog:{w}x{h}:{url}");
            self.enqueue(&key, || CoverJob::Catalog {
                key: key.clone(),
                url: url.into(),
                width: w,
                height: h,
            });
            return self.preview(&key, width, height, scale);
        }
        #[cfg(not(all(feature = "flutter-skia", any(windows, target_os = "android"))))]
        let _ = cache_width;
        self.request(url);
        self.preview(url, width, height, scale)
    }

    pub fn request_local(&self, path: &str) {
        if path.is_empty() || !Path::new(path).is_file() {
            return;
        }
        let key = local_key(path);
        let mut states = self.states.lock().unwrap_or_else(|e| e.into_inner());
        if states.contains_key(&key) {
            return;
        }
        states.insert(key.clone(), CoverState::Pending);
        let sent = self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(CoverJob::Local(path.to_string())).is_ok());
        if !sent {
            states.insert(key, CoverState::Failed);
        }
    }

    pub fn is_busy(&self) -> bool {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|state| matches!(state, CoverState::Pending))
    }

    pub fn poll(&self) -> bool {
        let mut changed = false;
        loop {
            match self.results.try_recv() {
                Ok(CoverResult::Ready(url, image)) => {
                    self.states
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(url, CoverState::Ready(image));
                    changed = true;
                }
                Ok(CoverResult::Failed(url)) => {
                    self.states
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(url, CoverState::Failed);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => return changed,
                Err(mpsc::TryRecvError::Disconnected) => return changed,
            }
        }
    }

    pub fn preview(
        &self,
        url: &str,
        logical_width: f32,
        logical_height: f32,
        scale_factor: f64,
    ) -> Option<CoverPreview> {
        if url.is_empty() || logical_width <= 0.0 || logical_height <= 0.0 {
            return None;
        }
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let target_width =
            ((f64::from(logical_width) * scale).ceil() as u32).clamp(1, MAX_PREVIEW_PIXELS);
        let target_height =
            ((f64::from(logical_height) * scale).ceil() as u32).clamp(1, MAX_PREVIEW_PIXELS);
        let cache_key = (url.to_string(), target_width as u16, target_height as u16);
        if let Some(preview) = self
            .previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&cache_key)
            .cloned()
        {
            return Some(preview);
        }
        let source = {
            let states = self.states.lock().unwrap_or_else(|e| e.into_inner());
            match states.get(url) {
                Some(CoverState::Ready(image)) => Arc::clone(image),
                _ => return None,
            }
        };
        let preview = render_preview(&source, target_width as u16, target_height as u16);
        self.previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cache_key, preview.clone());
        Some(preview)
    }

    pub fn preview_local(
        &self,
        path: &str,
        logical_width: f32,
        logical_height: f32,
        scale_factor: f64,
    ) -> Option<CoverPreview> {
        self.preview(
            &local_key(path),
            logical_width,
            logical_height,
            scale_factor,
        )
    }
}

fn local_key(path: &str) -> String {
    format!("local:{path}")
}

fn read_local_image(path: &str) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() == 0 || metadata.len() > MAX_LOCAL_BYTES {
        return Err("封面文件为空或过大".into());
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_LOCAL_BYTES {
        return Err("封面文件过大".into());
    }
    Ok(bytes)
}

fn decode_cover(bytes: &[u8]) -> Result<RgbaImage, String> {
    let decoded =
        image::load_from_memory(bytes).map_err(|error| format!("图片解码失败：{error}"))?;
    let rgba = decoded.to_rgba8();
    if rgba.width() == 0 || rgba.height() == 0 {
        return Err("图片尺寸为空".into());
    }
    Ok(rgba)
}

fn render_preview(source: &RgbaImage, target_width: u16, target_height: u16) -> CoverPreview {
    if source.dimensions() == (target_width.into(), target_height.into()) {
        return CoverPreview {
            width: target_width,
            height: target_height,
            rgba: Arc::from(source.as_raw().as_slice()),
        };
    }
    let source_width = source.width() as f64;
    let source_height = source.height() as f64;
    let target_aspect = f64::from(target_width) / f64::from(target_height);
    let source_aspect = source_width / source_height;
    let (crop_x, crop_y, crop_width, crop_height) = if source_aspect > target_aspect {
        let width = (source_height * target_aspect).max(1.0);
        (
            ((source_width - width) / 2.0).floor(),
            0.0,
            width,
            source_height,
        )
    } else {
        let height = (source_width / target_aspect).max(1.0);
        (
            0.0,
            ((source_height - height) / 2.0).floor(),
            source_width,
            height,
        )
    };
    let x = (crop_x.round() as u32).min(source.width().saturating_sub(1));
    let y = (crop_y.round() as u32).min(source.height().saturating_sub(1));
    let width = (crop_width.round() as u32).clamp(1, source.width() - x);
    let height = (crop_height.round() as u32).clamp(1, source.height() - y);
    let cropped = image::imageops::crop_imm(source, x, y, width, height).to_image();
    let resized = image::imageops::resize(
        &cropped,
        u32::from(target_width),
        u32::from(target_height),
        image::imageops::FilterType::Triangle,
    );
    CoverPreview {
        width: target_width,
        height: target_height,
        rgba: Arc::from(resized.into_raw()),
    }
}

fn fetch_cover(url: &str) -> Result<Vec<u8>, String> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let parsed = Url::parse(url).map_err(|error| format!("图片地址无效：{error}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("图片地址仅支持 HTTP 或 HTTPS".into());
    }
    let agent = AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .redirects(10)
            .build()
    });
    let mut request = agent.get(url);
    if parsed.host_str() == Some("t.vndb.org") {
        request = request
            .set("User-Agent", VNDB_USER_AGENT)
            .set("Referer", "https://vndb.org/");
    }
    let response = request
        .call()
        .map_err(|error| format!("封面请求失败：{error}"))?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_DOWNLOAD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("读取封面失败：{error}"))?;
    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err("封面文件过大".into());
    }
    if bytes.is_empty() {
        return Err("封面响应为空".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;
    use std::io::Cursor;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = DynamicImage::ImageRgba8(RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([(x * 32) as u8, (y * 48) as u8, 90, 255])
        }));
        let mut bytes = Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("encode fixture PNG");
        bytes.into_inner()
    }

    fn wait(loader: &CoverLoader) {
        for _ in 0..2000 {
            loader.poll();
            if !loader.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("cover workers did not settle");
    }

    #[test]
    fn native_decode_and_cover_crop_produce_the_requested_raster_size() {
        let payload = png(4, 2);
        let loader = CoverLoader::with_fetcher(move |url| {
            assert_eq!(url, "https://images.example/wide.png");
            Ok(payload.clone())
        });
        loader.request("https://images.example/wide.png");
        assert!(loader.is_busy());
        wait(&loader);
        assert!(!loader.poll());
        let preview = loader
            .preview("https://images.example/wide.png", 40.0, 40.0, 2.0)
            .expect("decoded preview");
        assert_eq!((preview.width, preview.height), (80, 80));
        assert_eq!(preview.rgba.len(), 80 * 80 * 4);
        assert!(preview.rgba.chunks_exact(4).all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn bad_payload_is_a_placeholder_and_requests_are_deduplicated() {
        let calls = Arc::new(Mutex::new(0_u32));
        let loader = CoverLoader::with_fetcher({
            let calls = Arc::clone(&calls);
            move |_| {
                *calls.lock().expect("calls") += 1;
                Err("offline".into())
            }
        });
        loader.request("https://images.example/bad.webp");
        loader.request("https://images.example/bad.webp");
        wait(&loader);
        assert_eq!(*calls.lock().expect("calls"), 1);
        assert!(
            loader
                .preview("https://images.example/bad.webp", 160.0, 160.0, 1.0)
                .is_none()
        );
        loader.request("");
        assert!(!loader.is_busy());
    }

    #[test]
    fn invalid_network_scheme_is_rejected_before_ureq() {
        assert!(fetch_cover("file:///secret.png").is_err());
    }
}
