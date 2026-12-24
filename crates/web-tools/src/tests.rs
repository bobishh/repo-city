use std::{fs, io::Read};

#[test]
fn rebuilding_keeps_pinned_engines_and_cleans_only_managed_versions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for engine in ["game", "game-gl"] {
        fs::create_dir_all(root.join(engine).join("a".repeat(24))).unwrap();
    }
    let seo = ["robots.txt", "sitemap.xml", "assets/og.jpg"];
    fs::create_dir(root.join("assets")).unwrap();
    for name in seo {
        fs::copy(
            std::path::Path::new("../../web").join(name),
            root.join(name),
        )
        .unwrap();
    }
    for version in 0..4 {
        for engine in ["game", "game-gl"] {
            let folder = root.join(engine);
            fs::write(folder.join("repo_city_bg.wasm"), [version]).unwrap();
            fs::write(
                folder.join("repo_city.js"),
                "const ret = arg0.createShaderModule(arg1);",
            )
            .unwrap();
        }
        super::package::build(root, version == 3).unwrap();
        for name in seo {
            assert_eq!(
                fs::read(root.join(name)).unwrap(),
                fs::read(std::path::Path::new("../../web").join(name)).unwrap()
            );
        }
        let html = fs::read_to_string(root.join("index.html")).unwrap();
        for (engine, attr) in [
            ("game", "data-engine-build"),
            ("game-gl", "data-engine-gl-build"),
        ] {
            let folder = root.join(engine);
            let id = super::fingerprint(&html, attr).unwrap();
            assert_eq!(
                fs::read_link(folder.join("repo_city_bg.wasm.gz")).unwrap(),
                std::path::Path::new(id).join("repo_city_bg.wasm.gz")
            );
            let gzip = fs::File::open(folder.join("repo_city_bg.wasm.gz")).unwrap();
            let mut bytes = vec![];
            flate2::read::GzDecoder::new(gzip)
                .read_to_end(&mut bytes)
                .unwrap();
            assert_eq!(bytes, [version]);
            assert!(folder.join("a".repeat(24)).exists());
            let count = fs::read_dir(folder)
                .unwrap()
                .flatten()
                .filter(|f| f.file_type().unwrap().is_dir())
                .count();
            assert_eq!(
                count,
                if version == 3 {
                    3
                } else {
                    2 + version as usize
                }
            );
        }
    }
}
