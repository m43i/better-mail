use super::*;
use reqwest::StatusCode;

pub(super) struct Resource {
    pub url: Url,
    pub etag: String,
    pub body: String,
}

impl CalDav {
    pub(super) fn read_resource(&self, url: Url) -> Result<Option<Resource>> {
        let reply = self
            .client
            .get(url.clone())
            .basic_auth(&self.user, Some(&self.password))
            .send()
            .map_err(|e| service("Calendar object")(e.without_url()))?;
        if reply.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !reply.status().is_success() {
            return Err(service("Calendar object")(reply.status()));
        }
        let etag = reply
            .headers()
            .get("ETag")
            .and_then(|v| v.to_str().ok())
            .filter(|v| !v.is_empty())
            .ok_or_else(invalid)?
            .to_string();
        let body = reply.text().map_err(service("Calendar object"))?;
        Ok(Some(Resource { url, etag, body }))
    }
    pub(super) fn send_calendar(
        &self,
        method: Method,
        url: &Url,
        condition: (&str, &str),
        body: Option<String>,
    ) -> Result<StatusCode> {
        let mut req = self
            .client
            .request(method, url.clone())
            .basic_auth(&self.user, Some(&self.password))
            .header(condition.0, condition.1);
        if let Some(text) = body {
            req = req
                .header("Content-Type", "text/calendar; charset=utf-8")
                .body(text);
        }
        let status = req
            .send()
            .map_err(|e| service("Calendar edit")(e.without_url()))?
            .status();
        if status.is_success() || status == StatusCode::PRECONDITION_FAILED {
            Ok(status)
        } else {
            Err(service("Calendar edit")(status))
        }
    }
}
