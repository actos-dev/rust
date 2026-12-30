//! Legal document discovery and retrieval endpoints.

pub use actos_types::legal::{
    CURRENT_LEGAL_VERSION, LegalDocumentLink, LegalDocumentResponse, LegalDocumentsMap,
    LegalIndexResponse, LegalProblemLinks,
};
use reqwest::Method;

use crate::error::Result;
use crate::transport::Transport;

/// Client for `/legal` and `/legal/{doc}` API endpoints.
#[derive(Debug, Clone, Copy)]
pub struct Legal<'a> {
    pub(crate) transport: &'a Transport,
}

impl<'a> Legal<'a> {
    pub(crate) fn new(transport: &'a Transport) -> Self {
        Self { transport }
    }

    /// Lists published legal documents and the current legal version via `GET /legal`.
    ///
    /// No authentication is required.
    pub async fn index(&self) -> Result<LegalIndexResponse> {
        let builder = self.transport.request(Method::GET, "/legal")?;
        self.transport.execute_json(builder).await
    }

    /// Fetches a single legal document via `GET /legal/{doc}`.
    ///
    /// Valid `doc` slugs are `"terms"`, `"privacy"`, `"cookies"`, and `"rules"`.
    /// Pass `lang` as `Some("tr")` or `Some("en")` to override language negotiation;
    /// when `None`, the server negotiates from `Accept-Language` (defaulting to `"en"`).
    ///
    /// No authentication is required.
    pub async fn get(&self, doc: &str, lang: Option<&str>) -> Result<LegalDocumentResponse> {
        let path = format!("/legal/{doc}");
        let mut builder = self.transport.request(Method::GET, &path)?;
        if let Some(lang) = lang {
            builder = builder.query(&[("lang", lang)]);
        }
        self.transport.execute_json(builder).await
    }
}
