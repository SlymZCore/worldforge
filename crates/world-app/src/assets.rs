//! The files of the page, also carried by the program so that the exe alone is enough.

use std::borrow::Cow;
use std::fs;
use std::path::Path;

macro_rules! embedded {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../static/", $name)) as &[u8])),*]
    };
}

static EMBEDDED: &[(&str, &[u8])] = embedded![
    "index.html",
    "style.css",
    "app.js",
    "treegen.js",
    "trees.js",
    "materials.js",
    "geology.js",
    "light.js",
    "displace.js",
    "render.js",
    "water.js",
    "shadows.js",
    "occlusion.js",
    "air.js",
    "clouds.js",
    "sketch.js",
    "trace.js",
    "saves.js",
    "brush.js",
    "ruler.js",
    "favicon.ico",
];

/// Whether `name` is one of the files of the page.
pub fn has(name: &str) -> bool {
    EMBEDDED.iter().any(|(n, _)| *n == name)
}

/// File `name` of `dir`, the `static` folder of the developers, or its embedded copy when there is no such folder.
pub fn read(dir: &Path, name: &str) -> Option<Cow<'static, [u8]>> {
    // Any other program may have a `static` folder where this one was started.
    if dir.join("index.html").exists() {
        return fs::read(dir.join(name)).ok().map(Cow::Owned);
    }
    EMBEDDED.iter().find(|(n, _)| *n == name).map(|(_, bytes)| Cow::Borrowed(*bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_of_the_page_is_embedded() {
        let disk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../static");
        for entry in fs::read_dir(&disk).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(read(Path::new("nowhere"), &name).is_some(), "{name} is not embedded");
        }
    }
}
