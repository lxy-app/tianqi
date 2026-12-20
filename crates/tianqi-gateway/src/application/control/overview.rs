#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ServiceMetadata {
    service: &'static str,
    version: &'static str,
}

impl ServiceMetadata {
    #[must_use]
    pub(crate) const fn new(service: &'static str, version: &'static str) -> Self {
        Self { service, version }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct OverviewView {
    pub(crate) service: &'static str,
    pub(crate) version: &'static str,
    pub(crate) status: &'static str,
    pub(crate) ready: bool,
}

#[must_use]
pub(crate) fn get_overview(metadata: ServiceMetadata, ready: bool) -> OverviewView {
    OverviewView {
        service: metadata.service,
        version: metadata.version,
        status: "engineering-baseline",
        ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_uses_supplied_metadata_and_readiness() {
        let view = get_overview(ServiceMetadata::new("test-gateway", "1.2.3"), false);

        assert_eq!(
            view,
            OverviewView {
                service: "test-gateway",
                version: "1.2.3",
                status: "engineering-baseline",
                ready: false,
            }
        );
    }
}
