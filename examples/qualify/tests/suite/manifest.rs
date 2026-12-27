//! The web manifest and the icons (ADR 0025). No check of installation.

use crate::open;

/// Reads the manifest and its icons, and writes into `window.found` what each
/// image shows: its size, its corner, and how far from the middle its mark
/// reaches, as a part of the width.
const READ: &str = r"(window.found = null,
(async () => {
    const link = document.querySelector('link[rel=manifest]');
    const answer = await fetch(link.href);
    const manifest = await answer.json();
    const apple = document.querySelector('link[rel=apple-touch-icon]').getAttribute('href');
    const images = [...manifest.icons, { src: apple, sizes: '180x180', purpose: 'apple' }];
    const icons = [];
    for (const icon of images) {
        const image = new Image();
        image.src = icon.src;
        await image.decode();
        const canvas = document.createElement('canvas');
        canvas.width = image.naturalWidth;
        canvas.height = image.naturalHeight;
        // Safari of a runner refuses to read the pixels of a canvas that it
        // draws on the GPU.
        const context = canvas.getContext('2d', { willReadFrequently: true });
        context.drawImage(image, 0, 0);
        const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
        const corner = data.slice(0, 4).join();
        let reach = 0;
        for (let y = 0; y < canvas.height; y++) {
            for (let x = 0; x < canvas.width; x++) {
                const at = (y * canvas.width + x) * 4;
                if (data.slice(at, at + 4).join() !== corner) {
                    const far = Math.hypot(x - canvas.width / 2, y - canvas.height / 2);
                    reach = Math.max(reach, far / canvas.width);
                }
            }
        }
        icons.push({
            declared: icon.sizes,
            size: `${image.naturalWidth}x${image.naturalHeight}`,
            purpose: icon.purpose ?? 'any',
            corner,
            reach,
        });
    }
    window.found = {
        type: answer.headers.get('content-type'),
        name: manifest.name,
        display: manifest.display,
        theme: document.querySelector('meta[name=theme-color]')?.content,
        icons,
    };
})().catch(problem => window.found = { problem: String(problem) }),
null)";

/// Matrix: manifest and icons. The link, the type, and each icon decodes. The
/// icons have no frame: their corner is the background color, and the mark
/// stays inside the circle that a maskable icon can be cut to (M7).
#[tokio::test]
#[ignore = "needs any browser"]
async fn the_manifest_and_each_icon_can_be_read() {
    let (_server, page) = open("/").await;
    page.eval(READ).await;
    page.wait_for("the manifest", "window.found !== null").await;
    let found = page.eval("window.found").await;
    assert_eq!(found["problem"], serde_json::Value::Null, "{found}");
    let kind = found["type"].as_str().expect("a content type");
    assert!(kind.starts_with("application/manifest+json"), "{kind}");
    assert_eq!(found["name"], "Qualify");
    assert_eq!(found["display"], "standalone");
    assert_eq!(found["theme"], "#0f6b4f");
    let icons = found["icons"].as_array().expect("icons");
    let kinds: Vec<_> = icons
        .iter()
        .map(|icon| (icon["declared"].clone(), icon["purpose"].clone()))
        .collect();
    let expected = [
        ("192x192", "any"),
        ("512x512", "any"),
        ("512x512", "maskable"),
        ("180x180", "apple"),
    ];
    assert_eq!(
        kinds,
        expected.map(|(size, purpose)| (size.into(), purpose.into()))
    );
    for icon in icons {
        assert_eq!(icon["declared"], icon["size"], "{icon}");
        assert_eq!(icon["corner"], "15,107,79,255", "{icon}");
        let reach = icon["reach"].as_f64().expect("a number");
        assert!(reach > 0.1 && reach <= 0.4, "{icon}");
    }
}
