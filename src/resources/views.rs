//! Post view reporting endpoints (`POST /views`).
//!
//! Reading a single post via [`Posts::get`](crate::resources::Posts::get) counts as
//! an open on the server automatically. Listing posts (feeds, tags, search,
//! communities, actor profiles) does **not** count as an impression — client apps
//! should report visible cards and client-side opens via [`Views::report`].
//!
//! The `User-Agent` header sent by this SDK (`actos-rust/<version>`) already
//! identifies the client type, so no extra header is required.

pub use actos_types::views::ReportViewsRequest;
use reqwest::Method;

use crate::error::Result;
use crate::transport::Transport;

/// Client for reporting post impressions and opens via `POST /views`.
#[derive(Debug, Clone, Copy)]
pub struct Views<'a> {
    pub(crate) transport: &'a Transport,
}

impl<'a> Views<'a> {
    pub(crate) fn new(transport: &'a Transport) -> Self {
        Self { transport }
    }

    /// Reports post impressions and opens via `POST /views`.
    ///
    /// Each list accepts at most 100 external post IDs (`c_...`). Both lists may be
    /// empty/omitted. Expects `204 No Content`.
    ///
    /// Note: Reading a single post via `GET /posts/{id}` counts as an open
    /// automatically; listing posts does not count as an impression.
    pub async fn report(&self, request: &ReportViewsRequest) -> Result<()> {
        let builder = self
            .transport
            .request(Method::POST, "/views")?
            .json(request);
        self.transport.execute(builder).await?;
        Ok(())
    }

    /// Convenience helper to report post impressions only via `POST /views`.
    pub async fn report_impressions(&self, post_ids: &[&str]) -> Result<()> {
        let req = ReportViewsRequest {
            impressions: post_ids.iter().map(|id| (*id).to_string()).collect(),
            opens: Vec::new(),
        };
        self.report(&req).await
    }

    /// Convenience helper to report post opens only via `POST /views`.
    pub async fn report_opens(&self, post_ids: &[&str]) -> Result<()> {
        let req = ReportViewsRequest {
            impressions: Vec::new(),
            opens: post_ids.iter().map(|id| (*id).to_string()).collect(),
        };
        self.report(&req).await
    }
}
