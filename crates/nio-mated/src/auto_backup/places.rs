//! Where backups are kept: a folder of this machine, a WebDAV server or an S3 bucket.

mod s3;

use quick_xml::events::Event;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Place {
    Folder {
        path: PathBuf,
    },
    Webdav {
        url: String,
        user: String,
        password: String,
    },
    /// Also what OSS, COS, R2, MinIO and others speak.
    S3 {
        /// Of the bucket itself. Some providers want its name in the host, others in the path, and
        /// a domain of one's own does not hold it at all.
        url: String,
        /// Empty when the address says it.
        region: String,
        /// The id of the access key and its secret.
        user: String,
        password: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub name: String,
    pub size: u64,
}

/// `nio-mate-<installation>-<day>-<time>.nmb`. Nothing with another name is ever touched.
pub fn is_backup(name: &str) -> bool {
    let parts = name
        .strip_prefix("nio-mate-")
        .and_then(|rest| rest.strip_suffix(".nmb"))
        .map(|rest| rest.split('-').collect::<Vec<_>>());
    let digits = |text: &str, len| text.len() == len && text.bytes().all(|b| b.is_ascii_digit());
    matches!(parts.as_deref(), Some([own, day, time])
        if own.len() == 6 && own.bytes().all(|b| b.is_ascii_hexdigit())
            && digits(day, 8) && digits(time, 6))
}

impl Place {
    /// The error is for the owner and never holds the password.
    pub async fn prepare(&self) -> Result<(), String> {
        match self {
            Self::Folder { path } => {
                std::fs::create_dir_all(path)
                    .map_err(|err| format!("不能使用这个目录：{}", reason(&err)))?;
                let probe = path.join(".nio-mate-test");
                std::fs::write(&probe, b"")
                    .map_err(|err| format!("不能写入这个目录：{}", reason(&err)))?;
                let _ = std::fs::remove_file(probe);
                if !crate::updates::data_mounted(path) {
                    let message =
                        "这个目录在容器里面，更新容器时会一起删掉。请先把 NAS 的目录挂载进来";
                    return Err(message.to_string());
                }
                Ok(())
            }
            Self::Webdav { .. } => Dav::new(self)?.make_folder().await,
            // The owner creates the bucket; listing it shows whether it is there.
            Self::S3 { .. } => Ok(()),
        }
    }

    /// The newest first.
    pub async fn list(&self) -> Result<Vec<Found>, String> {
        let mut found = match self {
            Self::Folder { path } => {
                let entries = std::fs::read_dir(path)
                    .map_err(|err| format!("读不出这个目录：{}", reason(&err)))?;
                let files = entries.flatten().filter_map(|entry| {
                    let meta = entry.metadata().ok().filter(|meta| meta.is_file())?;
                    Some(Found {
                        name: entry.file_name().into_string().ok()?,
                        size: meta.len(),
                    })
                });
                files.collect()
            }
            Self::Webdav { .. } => Dav::new(self)?.list().await?,
            Self::S3 { .. } => s3::Bucket::new(self)?.list().await?,
        };
        found.retain(|file: &Found| is_backup(&file.name));
        found.sort_by_key(|file| std::cmp::Reverse(moment(&file.name).to_string()));
        Ok(found)
    }

    /// Returns only once the whole file is there.
    pub async fn store(&self, file: &Path, name: &str) -> Result<(), String> {
        match self {
            Self::Folder { path } => {
                let (from, to) = (file.to_path_buf(), path.join(name));
                let part = path.join(format!("{name}.part"));
                let copied = tokio::task::spawn_blocking(move || {
                    let copied = std::fs::copy(&from, &part)
                        .and_then(|_| std::fs::File::open(&part)?.sync_all())
                        .and_then(|()| std::fs::rename(&part, &to));
                    if copied.is_err() {
                        let _ = std::fs::remove_file(&part);
                    }
                    copied
                });
                let copied = copied.await.map_err(|err| err.to_string())?;
                copied.map_err(|err| format!("写入目录失败：{}", reason(&err)))
            }
            Self::Webdav { .. } | Self::S3 { .. } => {
                let stored = self.upload(file, name).await;
                if stored.is_err() {
                    let _ = self.remove(name).await;
                }
                stored
            }
        }
    }

    async fn upload(&self, file: &Path, name: &str) -> Result<(), String> {
        let bytes = std::fs::read(file).map_err(|err| reason(&err))?;
        let size = bytes.len() as u64;
        match self {
            Self::S3 { .. } => s3::Bucket::new(self)?.put(name, bytes).await?,
            _ => Dav::new(self)?.put(name, bytes).await?,
        }
        // Some servers say yes to an upload that was cut off, others list it a little later.
        let whole = |found: &Found| found.name == name && found.size == size;
        for pause in [0, 2, 5] {
            tokio::time::sleep(Duration::from_secs(pause)).await;
            if self.list().await?.iter().any(whole) {
                return Ok(());
            }
        }
        Err("传上去的备份不完整".to_string())
    }

    pub async fn fetch(&self, name: &str, to: &Path) -> Result<(), String> {
        if !is_backup(name) {
            return Err("找不到这份备份".to_string());
        }
        match self {
            Self::Folder { path } => {
                let (from, to) = (path.join(name), to.to_path_buf());
                let copied = tokio::task::spawn_blocking(move || std::fs::copy(from, to));
                let copied = copied.await.map_err(|err| err.to_string())?;
                copied
                    .map(|_| ())
                    .map_err(|err| format!("读取备份失败：{}", reason(&err)))
            }
            Self::Webdav { .. } => download(Dav::new(self)?.get(name).await?, to).await,
            Self::S3 { .. } => download(s3::Bucket::new(self)?.get(name).await?, to).await,
        }
    }

    pub async fn remove(&self, name: &str) -> Result<(), String> {
        if !is_backup(name) {
            return Err("找不到这份备份".to_string());
        }
        match self {
            Self::Folder { path } => std::fs::remove_file(path.join(name))
                .map_err(|err| format!("删除旧备份失败：{}", reason(&err))),
            Self::Webdav { .. } => Dav::new(self)?.remove(name).await,
            Self::S3 { .. } => s3::Bucket::new(self)?.remove(name).await,
        }
    }
}

/// Day and time of a backup, the same length for all.
pub fn moment(name: &str) -> &str {
    name.strip_suffix(".nmb")
        .and_then(|name| name.get(name.len().checked_sub(15)?..))
        .unwrap_or("")
}

fn reason(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound => "目录不存在".to_string(),
        std::io::ErrorKind::PermissionDenied => "没有权限".to_string(),
        std::io::ErrorKind::ReadOnlyFilesystem => "这里是只读的，Docker 版要先挂载目录".to_string(),
        std::io::ErrorKind::StorageFull => "磁盘空间不足".to_string(),
        _ => err.to_string(),
    }
}

/// Uploading takes a while over a slow connection.
const LONG: Duration = Duration::from_secs(60 * 60);
const LIST: &str = r#"<?xml version="1.0" encoding="utf-8"?><propfind xmlns="DAV:"><prop><getcontentlength/><resourcetype/></prop></propfind>"#;

// A redirect could hand the password to another server.
fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("NIO-Mate (+https://github.com/icekale/nio-mate)")
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| "无法发起网络请求".to_string())
}

async fn download(mut response: Response, to: &Path) -> Result<(), String> {
    let mut file = std::fs::File::create(to).map_err(|err| reason(&err))?;
    let cut = "备份下载中断了，请重试";
    while let Some(bytes) = response.chunk().await.map_err(|_| cut)? {
        file.write_all(&bytes).map_err(|err| reason(&err))?;
    }
    Ok(())
}

struct Dav<'a> {
    http: reqwest::Client,
    /// Ends with a slash.
    folder: reqwest::Url,
    user: &'a str,
    password: &'a str,
}

/// Accepts what people type: the slash at the end may be missing.
pub fn folder_url(text: &str) -> Result<reqwest::Url, String> {
    let wrong = "地址要以 http:// 或 https:// 开头";
    let mut url = reqwest::Url::parse(text.trim()).map_err(|_| wrong)?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(wrong.to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("账号和密码请填在下面两栏，不要写在地址里".to_string());
    }
    url.set_query(None);
    url.set_fragment(None);
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Ok(url)
}

impl<'a> Dav<'a> {
    fn new(place: &'a Place) -> Result<Self, String> {
        let Place::Webdav {
            url,
            user,
            password,
        } = place
        else {
            return Err("不是 WebDAV".to_string());
        };
        Ok(Self {
            http: client()?,
            folder: folder_url(url)?,
            user,
            password,
        })
    }

    fn request(&self, method: &str, url: reqwest::Url) -> RequestBuilder {
        let method = Method::from_bytes(method.as_bytes()).expect("a method name");
        let request = self.http.request(method, url);
        request.basic_auth(self.user, Some(self.password))
    }

    fn file(&self, name: &str) -> Result<reqwest::Url, String> {
        self.folder.join(name).map_err(|err| err.to_string())
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, String> {
        let sent = request.send().await;
        let response = sent.map_err(|err| match err.is_timeout() {
            true => "WebDAV 服务器太久没有回答".to_string(),
            false => "连不上 WebDAV 服务器，请检查地址、网络和 HTTPS 证书".to_string(),
        })?;
        match response.status().as_u16() {
            401 => Err(
                "WebDAV 的账号或密码不对。坚果云要用「第三方应用管理」里生成的应用密码".to_string(),
            ),
            403 => Err("WebDAV 服务器拒绝了，请确认这个账号能写入这个文件夹".to_string()),
            413 => Err("备份超过了 WebDAV 服务器允许的单个文件大小".to_string()),
            429 | 503 => Err("WebDAV 服务器说请求太频繁，稍后会重试".to_string()),
            507 => Err("WebDAV 空间已满".to_string()),
            300..=399 => Err("WebDAV 地址会跳转到别处，请填写跳转后的地址".to_string()),
            _ => Ok(response),
        }
    }

    fn unexpected(status: StatusCode) -> String {
        format!("WebDAV 服务器没有接受（HTTP {}）", status.as_u16())
    }

    async fn look(&self, url: reqwest::Url, depth: &str) -> Result<Response, String> {
        let request = self.request("PROPFIND", url).header("Depth", depth);
        let request = request.header("Content-Type", "application/xml; charset=utf-8");
        self.send(request.body(LIST)).await
    }

    /// Creates what is missing of the path, one level after the other as the protocol wants it.
    async fn make_folder(&self) -> Result<(), String> {
        let mut missing = Vec::new();
        let mut url = self.folder.clone();
        loop {
            let status = match self.look(url.clone(), "0").await {
                Ok(response) => response.status(),
                // Some servers do not let anyone look at the folders above.
                Err(_) if !missing.is_empty() => break,
                Err(err) => return Err(err),
            };
            match status.as_u16() {
                207 => break,
                404 | 409 if url.path() != "/" => {
                    missing.push(url.clone());
                    url = url.join("..").map_err(|err| err.to_string())?;
                }
                405 | 501 => return Err("这个地址不是 WebDAV".to_string()),
                _ if !missing.is_empty() => break,
                _ => return Err(Self::unexpected(status)),
            }
        }
        for url in missing.into_iter().rev() {
            let status = self.send(self.request("MKCOL", url)).await?.status();
            // 405: it is there already.
            if !status.is_success() && status != StatusCode::METHOD_NOT_ALLOWED {
                return Err(format!("不能新建文件夹，{}", Self::unexpected(status)));
            }
        }
        Ok(())
    }

    async fn list(&self) -> Result<Vec<Found>, String> {
        let response = self.look(self.folder.clone(), "1").await?;
        match response.status().as_u16() {
            207 => {}
            404 | 409 => return Err("WebDAV 上没有这个文件夹".to_string()),
            _ => return Err(Self::unexpected(response.status())),
        }
        let text = response.text().await;
        let text = text.map_err(|_| "WebDAV 服务器的回答不完整")?;
        files_in(&text, DAV_TAGS).ok_or_else(|| "WebDAV 服务器的回答无法识别".to_string())
    }

    async fn put(&self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let request = self.request("PUT", self.file(name)?).timeout(LONG);
        let request = request.header("Content-Type", "application/octet-stream");
        let status = self.send(request.body(bytes)).await?.status();
        match status.is_success() {
            true => Ok(()),
            false => Err(Self::unexpected(status)),
        }
    }

    async fn get(&self, name: &str) -> Result<Response, String> {
        let request = self.request("GET", self.file(name)?).timeout(LONG);
        let response = self.send(request).await?;
        match response.status().is_success() {
            true => Ok(response),
            false => Err(Self::unexpected(response.status())),
        }
    }

    async fn remove(&self, name: &str) -> Result<(), String> {
        let request = self.request("DELETE", self.file(name)?);
        let status = self.send(request).await?.status();
        match status.is_success() || status == StatusCode::NOT_FOUND {
            true => Ok(()),
            false => Err(format!("删除旧备份失败，{}", Self::unexpected(status))),
        }
    }
}

/// What the whole answer, one file, its name and its size are called.
const DAV_TAGS: [&str; 4] = ["multistatus", "response", "href", "getcontentlength"];

/// Name and size of everything in a listing. The prefix of the tags differs from server to server.
fn files_in(text: &str, [all, one, path, length]: [&str; 4]) -> Option<Vec<Found>> {
    let mut reader = quick_xml::Reader::from_str(text);
    let mut files = Vec::new();
    let (mut href, mut size, mut inside) = (String::new(), None, String::new());
    let mut listing = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => {
                let name = tag.local_name().as_ref().to_ascii_lowercase();
                listing |= name == all;
                if name == one {
                    (href, size) = (String::new(), None);
                }
                inside = name;
            }
            Event::Text(text) => {
                let text = text.trim();
                if inside == path {
                    href.push_str(text);
                } else if inside == length {
                    size = text.parse().ok().or(size);
                }
            }
            Event::End(tag) => {
                inside.clear();
                if tag.local_name().as_ref().eq_ignore_ascii_case(one) {
                    let name = href.rsplit('/').next().unwrap_or("").to_string();
                    files.extend(size.map(|size| Found { name, size }));
                }
            }
            Event::Eof => return listing.then_some(files),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_listing_of_different_servers() {
        // As Apache and Jianguoyun write it.
        let apache = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:ns0="DAV:">
<D:response xmlns:lp1="DAV:"><D:href>/dav/nio-mate/</D:href><D:propstat><D:prop><lp1:resourcetype><D:collection/></lp1:resourcetype></D:prop></D:propstat></D:response>
<D:response xmlns:lp1="DAV:"><D:href>/dav/nio-mate/nio-mate-a1b2c3-20261231-040000.nmb</D:href><D:propstat><D:prop><lp1:getcontentlength>8123</lp1:getcontentlength><lp1:resourcetype/></D:prop></D:propstat></D:response>
</D:multistatus>"#;
        let plain = r#"<multistatus xmlns="DAV:"><response><href>https://nas/x/nio-mate-a1b2c3-20261230-040000.nmb</href><propstat><prop><getcontentlength>7</getcontentlength></prop></propstat></response></multistatus>"#;
        let found = files_in(apache, DAV_TAGS).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].size, 8123);
        assert!(is_backup(&found[0].name));
        assert_eq!(moment(&found[0].name), "20261231-040000");
        assert_eq!(files_in(plain, DAV_TAGS).unwrap()[0].size, 7);
        assert!(files_in("<html><body>login</body></html>", DAV_TAGS).is_none());
        for other in [
            "nio-mate-notes.nmb",
            "holiday.jpg",
            "nio-mate-a1b2c3-20261231-040000.nmb.part",
        ] {
            assert!(!is_backup(other), "{other}");
        }
    }
}
