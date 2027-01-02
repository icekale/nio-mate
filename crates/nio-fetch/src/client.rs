use crate::errors::{classify_session_response, NioError, NioErrorKind};
use crate::unreached::{reached, unreached};
use crate::urls::{
    signed_firefly, signed_onvo_get, signed_vehicle_get, APP_VERSION, FIREFLY_USER_AGENT,
    ONVO_USER_AGENT,
};
use crate::whitelist::{allowed_route, RouteKind};
use nio_auth::{Brand, SavedLogin, SessionMachine, WebLogin};
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;
use url::Url;

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: Url,
    pub method: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

pub trait Transport {
    fn send(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, String>> + Send;
}

pub trait Renewer {
    fn renew(&mut self, prior: &SavedLogin) -> impl Future<Output = Option<WebLogin>> + Send;
}

/// reqwest-based transport with the 20s timeout and no redirects required by the NIO client.
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, String> {
        Self::with_timeout(Duration::from_secs(20))
    }

    pub fn with_timeout(timeout: Duration) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client })
    }
}

impl Transport for ReqwestTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let method =
            reqwest::Method::from_bytes(request.method.as_bytes()).map_err(|e| e.to_string())?;
        let url = request.url;
        let mut builder = self.client.request(method, url.clone());
        for (key, value) in &request.headers {
            builder = builder.header(key, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let response = builder.send().await.map_err(|e| unreached(&url, &e))?;
        let status = response.status().as_u16();
        let body = response.bytes().await.map_err(|e| unreached(&url, &e))?;
        let body = body.to_vec();
        reached(&url);
        Ok(HttpResponse { status, body })
    }
}

pub struct SessionClient<'a, T: Transport> {
    pub machine: &'a mut SessionMachine,
    pub transport: &'a T,
    pub now_ms: i64,
}

fn auth_required() -> NioError {
    NioError::auth("请先登录蔚来账号")
}

impl<T: Transport> SessionClient<'_, T> {
    async fn ensure_refresh<R: Renewer>(&mut self, force: bool, renewer: &mut R) -> bool {
        let Some(prior) = self.machine.begin_refresh(force, self.now_ms) else {
            return false;
        };
        let result = renewer.renew(&prior).await;
        self.machine
            .complete_refresh(&prior, result, self.now_ms)
            .is_some()
    }

    fn build_request(
        input: &str,
        method: &str,
        headers: &BTreeMap<String, String>,
        body: Option<&str>,
        login: &SavedLogin,
        route: RouteKind,
        now_ms: i64,
    ) -> Result<HttpRequest, NioError> {
        let url = Url::parse(input).map_err(|e| NioError::generic(e.to_string()))?;
        let mut out = BTreeMap::new();
        for (key, value) in headers {
            let lower = key.to_lowercase();
            if lower == "cookie" || lower == "host" {
                continue;
            }
            out.insert(key.clone(), value.clone());
        }
        out.insert(
            "Authorization".to_string(),
            format!("Bearer {}", login.token),
        );
        let (token, device) = (&login.token, &login.device_id);
        let own_app = match login.brand {
            _ if route != RouteKind::Vehicle => None,
            Brand::Nio => None,
            Brand::Onvo => Some((
                ONVO_USER_AGENT,
                signed_onvo_get(input, token, device, now_ms),
            )),
            Brand::Firefly => Some((
                FIREFLY_USER_AGENT,
                signed_firefly(method, input, body, token, device, now_ms),
            )),
        };
        let target = if let Some((user_agent, signed)) = own_app {
            out.insert(
                "Accept".to_string(),
                "application/json,text/json,text/plain".to_string(),
            );
            out.insert("Accept-Language".to_string(), "zh-CN".to_string());
            out.insert("User-Agent".to_string(), user_agent.to_string());
            signed.map_err(NioError::generic)?
        } else if route == RouteKind::Vehicle {
            out.insert(
                "Accept".to_string(),
                "application/json,text/json,text/plain".to_string(),
            );
            out.insert(
                "Accept-Language".to_string(),
                "zh-CN,zh-Hans;q=0.9".to_string(),
            );
            out.insert(
                "User-Agent".to_string(),
                format!(
                    "VehicleWidgetExtension/{APP_VERSION} (com.do1.WeiLaiApp.NIOVehicleWidget; build:2672) Alamofire/5.9.1"
                ),
            );
            if url.path().ends_with("/status") {
                out.insert("widget_family".to_string(), "accessoryCircular".to_string());
                out.insert(
                    "widget_identifier".to_string(),
                    "widget.small.watch.nio.guardian".to_string(),
                );
            }
            signed_vehicle_get(input, &login.token, &login.device_id, now_ms)
                .map_err(NioError::generic)?
        } else {
            url
        };
        Ok(HttpRequest {
            url: target,
            method: method.to_string(),
            headers: out,
            body: body.map(str::to_string),
        })
    }

    async fn send_once(
        &self,
        request: &HttpRequest,
        route: RouteKind,
    ) -> Result<(HttpResponse, Option<Value>), NioError> {
        let response = self
            .transport
            .send(request.clone())
            .await
            .map_err(NioError::generic)?;
        let payload = response.json();
        let rvs = request.url.path().starts_with("/api/2/rvs/vehicle/");
        let widget = request.url.path().ends_with("/widget/info");
        if route == RouteKind::Vehicle {
            if let Some(err) =
                classify_session_response(rvs, widget, response.status, payload.as_ref())
            {
                return Err(err);
            }
        }
        Ok((response, payload))
    }

    /// Mirrors `fetchWithSession(session, input, init)`.
    pub async fn fetch<R: Renewer>(
        &mut self,
        input: &str,
        method: &str,
        headers: &BTreeMap<String, String>,
        body: Option<&str>,
        renewer: &mut R,
    ) -> Result<(HttpResponse, Option<Value>), NioError> {
        let url = Url::parse(input).map_err(|e| NioError::generic(e.to_string()))?;
        let route = allowed_route(&url, method)
            .ok_or_else(|| NioError::generic("该地址不支持蔚来账号授权"))?;

        self.ensure_refresh(false, renewer).await;
        let login = self.machine.current().cloned().ok_or_else(auth_required)?;
        let request =
            Self::build_request(input, method, headers, body, &login, route, self.now_ms)?;

        match self.send_once(&request, route).await {
            Ok(ok) => Ok(ok),
            Err(err) if err.kind == NioErrorKind::Auth => {
                if self.machine.current_token_matches(&login.token) {
                    self.machine.reject_current(&login.token);
                    self.ensure_refresh(false, renewer).await;
                }
                let Some(next) = self.machine.current().cloned() else {
                    return Err(err);
                };
                if next.profile != login.profile {
                    return Err(err);
                }
                if next.token == login.token {
                    if self.machine.status().message.is_empty() {
                        self.machine
                            .set_message("当前授权被拒绝，请检查账号权限或重新登录");
                    }
                    return Err(err);
                }
                let retry_request =
                    Self::build_request(input, method, headers, body, &next, route, self.now_ms)?;
                match self.send_once(&retry_request, route).await {
                    Ok(ok) => Ok(ok),
                    Err(retry_err) if retry_err.kind == NioErrorKind::Auth => {
                        self.machine
                            .set_message("新授权仍被拒绝，请检查账号权限或重新登录");
                        Err(retry_err)
                    }
                    Err(retry_err) => Err(retry_err),
                }
            }
            Err(err) => Err(err),
        }
    }
}
