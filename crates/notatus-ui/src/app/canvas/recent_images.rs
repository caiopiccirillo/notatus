//! Decoded images, kept only while they are likely to be shown again.
//!
//! GPUI keeps every image it ever decoded, and a photo takes up to a hundred
//! megabytes, so walking through a folder of them would fill the memory.

use gpui::{App, ImageCache, ImageCacheError, ImageCacheItem, RenderImage, Resource};
use gpui::{Entity, Window, prelude::*};
use std::sync::Arc;

/// How many bytes of decoded images are kept.
const BUDGET: usize = 256 * 1024 * 1024;

/// The image shown and the one before it stay whatever they take, so that
/// comparing the two never waits.
const ALWAYS_KEPT: usize = 2;

/// An image cache that lets go of the images shown longest ago.
pub(in crate::app) struct RecentImages {
    /// The latest shown last.
    images: Vec<(Resource, ImageCacheItem)>,
    budget: usize,
}

impl RecentImages {
    pub(in crate::app) fn new(cx: &mut App) -> Entity<Self> {
        let images = cx.new(|_| Self {
            images: Vec::new(),
            budget: BUDGET,
        });
        cx.observe_release(&images, |this, cx| {
            for (_, image) in this.images.drain(..) {
                if let Some(Ok(image)) = image.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        images
    }

    #[cfg(test)]
    pub(in crate::app) fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }

    /// File names of the images kept, the latest shown last.
    #[cfg(test)]
    pub(in crate::app) fn names(&self) -> Vec<String> {
        self.images
            .iter()
            .filter_map(|(source, _)| match source {
                Resource::Path(path) => Some(path.file_name()?.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    }

    fn make_room(&mut self, window: &mut Window, cx: &mut App) {
        let mut taken: usize = self.images.iter().map(|(_, image)| bytes(image)).sum();
        while taken > self.budget && self.images.len() > ALWAYS_KEPT {
            let (_, oldest) = self.images.remove(0);
            taken -= bytes(&oldest);
            if let Some(Ok(image)) = oldest.get() {
                // Frees its copy on the graphics card too.
                cx.drop_image(image, Some(window));
            }
        }
    }
}

/// What an image takes once it is decoded.
fn bytes(image: &ImageCacheItem) -> usize {
    let Some(Ok(image)) = image.get() else {
        return 0;
    };
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame))
        .map(<[u8]>::len)
        .sum()
}

impl ImageCache for RecentImages {
    fn load(
        &mut self,
        source: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let known = self.images.iter().position(|(kept, _)| kept == source);
        let image = match known {
            Some(position) => self.images.remove(position).1,
            None => ImageCacheItem::new(source, cx),
        };
        let shown = image.use_image(window);
        self.images.push((source.clone(), image));
        self.make_room(window, cx);
        shown
    }
}
