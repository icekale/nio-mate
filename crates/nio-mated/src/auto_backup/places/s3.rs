//! A bucket, with the four requests a backup needs, signed with AWS Signature Version 4.

use super::{client, files_in, folder_url, Found, Place, LONG};
use crate::persist::current_timestamp;
use hmac::{Hmac, Mac};
use nio_core::{local_day_key, DAY_MS};
use reqwest::{Method, Response, Url};
use sha2::{Digest, Sha256};

const TAGS: [&str; 4] = ["listbucketresult", "contents", "key", "size"];
/// A thousand files each.
const MOST_PAGES: usize = 100;

pub struct Bucket<'a> {
    http: reqwest::Client,
    /// Ends with a slash.
    url: Url,
    region: String,
    key: &'a str,
    secret: &'a str,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn mac(key: &[u8], text: &str) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac accepts any key");
    mac.update(text.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// The signature covers exactly this spelling.
fn encoded(text: &str) -> String {
    let encode = |byte: u8| match byte {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(encode).collect()
}

/// As most providers write it into the address. Those that do not, like R2 and MinIO, take the
/// oldest one of AWS.
fn region_in(host: &str) -> String {
    let labels: Vec<_> = host.split('.').collect();
    // From the end, because the name of a bucket can be anything.
    let found = (0..labels.len()).rev().find_map(|i| {
        let region = match labels[i] {
            "s3" | "cos" | "obs" => labels.get(i + 1)?,
            label => ["tos-s3-", "oss-"]
                .iter()
                .find_map(|start| label.strip_prefix(start))?,
        };
        region.contains('-').then_some(region)
    });
    let region = found.unwrap_or("us-east-1");
    region.trim_end_matches("-internal").to_string()
}

fn between<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0.trim())
}

fn refusal(status: u16, text: &str) -> String {
    let code = between(text, "Code").unwrap_or("");
    let why = match code {
        "InvalidAccessKeyId" | "SignatureDoesNotMatch" => {
            "S3 的 AccessKey ID 或 AccessKey Secret 不对"
        }
        "RequestTimeTooSkewed" => "这台设备的时间不准，S3 服务器拒绝了，请先校准时间",
        "NoSuchBucket" => "S3 上没有这个存储桶，请先新建，并检查地址里的桶名",
        "AuthorizationHeaderMalformed" | "InvalidRegionName" | "PermanentRedirect" => {
            "S3 的区域不对，请填写存储桶所在的区域，例如 cn-hangzhou"
        }
        "PublicEndpointForbidden" => {
            "阿里云不让这个账号用默认的公网地址，请给存储桶绑定自己的域名，再填那个域名"
        }
        "SecondLevelDomainForbidden" | "PathStyleDomainForbidden" => {
            "这家服务要把桶名写在域名里，例如 https://桶名.oss-cn-hangzhou.aliyuncs.com"
        }
        "AccessDenied" => "S3 服务器拒绝了，请确认这个 AccessKey 能列出、读写和删除存储桶里的文件",
        "" => return format!("S3 服务器没有接受（HTTP {status}）"),
        _ => return format!("S3 服务器没有接受（HTTP {status}，{code}）"),
    };
    why.to_string()
}

impl<'a> Bucket<'a> {
    pub fn new(place: &'a Place) -> Result<Self, String> {
        let Place::S3 {
            url,
            region,
            user,
            password,
        } = place
        else {
            return Err("不是 S3".to_string());
        };
        let url = folder_url(url)?;
        let region = match region.as_str() {
            "" => region_in(url.host_str().unwrap_or("")),
            region => region.to_string(),
        };
        Ok(Self {
            http: client()?,
            url,
            region,
            key: user,
            secret: password,
        })
    }

    /// The headers that prove who is asking.
    fn signed(
        &self,
        method: &str,
        url: &Url,
        body: &[u8],
        now: i64,
    ) -> [(&'static str, String); 3] {
        let day = local_day_key(now, 0).replace('-', "");
        let second = now.rem_euclid(DAY_MS) / 1000;
        let (hour, minute) = (second / 3600, second / 60 % 60);
        let time = format!("{day}T{hour:02}{minute:02}{:02}Z", second % 60);
        let host = match (url.host_str().unwrap_or(""), url.port()) {
            (host, Some(port)) => format!("{host}:{port}"),
            (host, None) => host.to_string(),
        };
        let (path, query) = (url.path(), url.query().unwrap_or(""));
        let hash = hex(&Sha256::digest(body));
        let names = "host;x-amz-content-sha256;x-amz-date";
        let request = format!(
            "{method}\n{path}\n{query}\nhost:{host}\nx-amz-content-sha256:{hash}\nx-amz-date:{time}\n\n{names}\n{hash}"
        );
        let scope = format!("{day}/{}/s3/aws4_request", self.region);
        let request = hex(&Sha256::digest(request));
        let text = format!("AWS4-HMAC-SHA256\n{time}\n{scope}\n{request}");
        let start = format!("AWS4{}", self.secret).into_bytes();
        let key = scope.split('/').fold(start, |key, part| mac(&key, part));
        let signature = hex(&mac(&key, &text));
        let proof = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={signature}",
            self.key
        );
        [
            ("authorization", proof),
            ("x-amz-content-sha256", hash),
            ("x-amz-date", time),
        ]
    }

    async fn send(&self, method: Method, url: Url, body: Vec<u8>) -> Result<Response, String> {
        let signed = self.signed(method.as_str(), &url, &body, current_timestamp());
        let listing = url.query().is_some();
        let mut request = self.http.request(method.clone(), url);
        // A whole backup goes one way or the other; listing and deleting are quick.
        if method != Method::DELETE && !listing {
            request = request.timeout(LONG);
        }
        for (name, value) in signed {
            request = request.header(name, value);
        }
        let sent = request.body(body).send().await;
        let response = sent.map_err(|err| match err.is_timeout() {
            true => "S3 服务器太久没有回答",
            false => "连不上 S3 服务器，请检查地址、网络和 HTTPS 证书",
        })?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status().as_u16();
        Err(refusal(status, &response.text().await.unwrap_or_default()))
    }

    fn file(&self, name: &str) -> Result<Url, String> {
        self.url.join(name).map_err(|err| err.to_string())
    }

    pub async fn list(&self) -> Result<Vec<Found>, String> {
        let mut files = Vec::new();
        let mut next = String::new();
        for _ in 0..MOST_PAGES {
            let mut url = self.url.clone();
            // In the order the signature wants.
            url.set_query(Some(&format!("{next}list-type=2&prefix=nio-mate-")));
            let response = self.send(Method::GET, url, Vec::new()).await?;
            let text = response.text().await;
            let text = text.map_err(|_| "S3 服务器的回答不完整")?;
            files.extend(files_in(&text, TAGS).ok_or(
                "这个地址不是存储桶。要带上桶名，例如 https://桶名.oss-cn-hangzhou.aliyuncs.com",
            )?);
            match between(&text, "NextContinuationToken").filter(|token| !token.is_empty()) {
                Some(token) => next = format!("continuation-token={}&", encoded(token)),
                None => return Ok(files),
            }
        }
        Err("S3 存储桶里的文件太多，请换一个专门放备份的桶".to_string())
    }

    pub async fn put(&self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let sent = self.send(Method::PUT, self.file(name)?, bytes).await;
        sent.map(|_| ())
    }

    pub async fn get(&self, name: &str) -> Result<Response, String> {
        self.send(Method::GET, self.file(name)?, Vec::new()).await
    }

    pub async fn remove(&self, name: &str) -> Result<(), String> {
        let sent = self.send(Method::DELETE, self.file(name)?, Vec::new());
        let sent = sent.await.map(|_| ());
        sent.map_err(|err| format!("删除旧备份失败，{err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_the_example_of_aws() {
        // "GET Bucket (List Objects)" in the documentation of Signature Version 4.
        let place = Place::S3 {
            url: "https://examplebucket.s3.amazonaws.com".into(),
            region: String::new(),
            user: "AKIAIOSFODNN7EXAMPLE".into(),
            password: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
        };
        let bucket = Bucket::new(&place).unwrap();
        let url = Url::parse("https://examplebucket.s3.amazonaws.com/?max-keys=2&prefix=J");
        let [(_, proof), _, (_, time)] =
            bucket.signed("GET", &url.unwrap(), b"", 1_369_353_600_000);
        assert_eq!(time, "20130524T000000Z");
        assert_eq!(proof, "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7");
        assert_eq!(encoded("1/a+b=~"), "1%2Fa%2Bb%3D~");
    }

    #[test]
    fn finds_the_region_in_the_address() {
        for (host, region) in [
            ("car.oss-cn-hangzhou.aliyuncs.com", "cn-hangzhou"),
            ("car.s3.oss-cn-beijing-internal.aliyuncs.com", "cn-beijing"),
            ("oss-backup.cos.ap-guangzhou.myqcloud.com", "ap-guangzhou"),
            ("car.obs.cn-north-4.myhuaweicloud.com", "cn-north-4"),
            ("car.tos-s3-cn-beijing.volces.com", "cn-beijing"),
            ("s3.us-west-004.backblazeb2.com", "us-west-004"),
            ("car.s3.amazonaws.com", "us-east-1"),
            ("0123.r2.cloudflarestorage.com", "us-east-1"),
            ("192.168.1.2", "us-east-1"),
        ] {
            assert_eq!(region_in(host), region, "{host}");
        }
    }

    #[test]
    fn says_what_is_wrong() {
        let text =
            "<?xml version=\"1.0\"?><Error><Code>NoSuchBucket</Code><Message>x</Message></Error>";
        assert!(refusal(404, text).contains("没有这个存储桶"));
        assert_eq!(
            refusal(400, "<Error><Code>Odd</Code></Error>"),
            "S3 服务器没有接受（HTTP 400，Odd）"
        );
        assert_eq!(refusal(502, "<html>"), "S3 服务器没有接受（HTTP 502）");
    }
}
