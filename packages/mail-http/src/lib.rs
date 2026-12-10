//! Account-scoped HTTP requests for the mail service APIs.
use mail_core::{MailError, Result, service};
use reqwest::{
    Method,
    blocking::{Client, RequestBuilder, Response},
};
use std::time::Duration;
use url::Url;

pub struct Api {
    base: Url,
    client: Client,
    token: String,
}
impl Api {
    pub fn new(base: &str, token: String) -> Result<Self> {
        Ok(Self {
            base: Url::parse(base).map_err(service("Service URL"))?,
            token,
            client: Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(service("HTTP client"))?,
        })
    }
    pub fn request(&self, method: Method, path: &[&str]) -> Result<RequestBuilder> {
        let mut url = self.base.clone();
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| MailError::Invalid("Invalid API base URL.".into()))?;
        segments.pop_if_empty();
        for part in path {
            if matches!(*part, "." | ".." | "") {
                return Err(MailError::Invalid("Invalid resource ID.".into()));
            }
            segments.push(part);
        }
        drop(segments);
        Ok(self.client.request(method, url).bearer_auth(&self.token))
    }
    /// Submit a Microsoft Graph batch at the API-version root, alongside the me resource.
    pub fn graph_batch(&self) -> Result<RequestBuilder> {
        let url = self
            .base
            .join("../$batch")
            .map_err(service("Graph batch URL"))?;
        Ok(self.client.post(url).bearer_auth(&self.token))
    }
    /// Graph returns absolute next links. Bearer credentials may only travel back to this API.
    pub fn next(&self, cursor: &str) -> Result<RequestBuilder> {
        let next = Url::parse(cursor).map_err(service("Page link"))?;
        if next.origin() != self.base.origin()
            || next.path_segments().and_then(|mut s| s.next())
                != self.base.path_segments().and_then(|mut s| s.next())
        {
            return Err(MailError::Invalid("Untrusted page link.".into()));
        }
        Ok(self.client.get(next).bearer_auth(&self.token))
    }
}
pub fn execute(req: RequestBuilder) -> Result<Response> {
    execute_optional(req)?.ok_or_else(|| service("Mail service")(reqwest::StatusCode::NOT_FOUND))
}
/// An absent resource is already gone when retiring a previously saved draft.
pub fn execute_optional(req: RequestBuilder) -> Result<Option<Response>> {
    let response = req
        .send()
        .map_err(|e| service("Mail service")(e.without_url()))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(service("Mail service")(response.status()));
    }
    Ok(Some(response))
}
