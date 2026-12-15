use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use reqwest::Url;

const NOTION_API_ORIGIN: &str = "https://api.notion.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndpointMode {
    Public,
    Loopback,
}

#[derive(Debug, Clone)]
pub struct NotionEndpoint {
    origin: Url,
    mode: EndpointMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointError {
    InvalidPort,
    InvalidOrigin,
}

impl NotionEndpoint {
    pub fn public_api() -> Result<Self, EndpointError> {
        Ok(Self {
            origin: Url::parse(NOTION_API_ORIGIN).map_err(|_error| EndpointError::InvalidOrigin)?,
            mode: EndpointMode::Public,
        })
    }

    pub fn local(port: u16) -> Result<Self, EndpointError> {
        if port == 0 {
            return Err(EndpointError::InvalidPort);
        }
        let address = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
        Ok(Self {
            origin: Url::parse(&format!("http://{address}"))
                .map_err(|_error| EndpointError::InvalidOrigin)?,
            mode: EndpointMode::Loopback,
        })
    }

    pub(crate) const fn origin(&self) -> &Url {
        &self.origin
    }

    pub(crate) const fn mode(&self) -> EndpointMode {
        self.mode
    }
}
