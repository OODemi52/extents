/// One generation per source selection, including when a path is reopened.
/// Completed generations still identify the displayed image for scope readback.
#[derive(Default)]
pub(super) struct ImageRequest {
    generation: u64,
    loading: bool,
}

impl ImageRequest {
    pub(super) fn begin_request(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    pub(super) fn is_request_active(&self, request_id: u64) -> bool {
        self.loading && self.generation == request_id
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn clear(&mut self) {
        self.loading = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_proxies_and_previous_generations_cannot_replace_the_photo() {
        let mut request = ImageRequest::default();
        let first = request.begin_request();
        let second = request.begin_request();
        assert!(!request.is_request_active(first));
        assert!(request.is_request_active(second));
        request.clear();
        assert!(!request.is_request_active(second));
        assert_eq!(request.generation(), second);
        let reopened = request.begin_request();
        assert!(!request.is_request_active(first));
        assert!(request.is_request_active(reopened));
    }
}
