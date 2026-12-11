//! MapLibre Native snapshots, the same renderer and styles Better Matrix uses.
use super::Place;
use mail_core::{MailError, Result, service};
use maplibre_native_ffi as mln;
use std::{path::Path, sync::Mutex, time::Duration};

/// Each offscreen session owns a graphics device: draw one map at a time.
static RENDERER: Mutex<()> = Mutex::new(());

pub(super) fn draw(
    place: &Place,
    dark: bool,
    width: u32,
    height: u32,
    cache: &Path,
) -> Result<Vec<u8>> {
    let style = if dark {
        include_str!("../styles/dark.json")
    } else {
        include_str!("../styles/light.json")
    };
    let (width, height) = (width.clamp(32, 2048), height.clamp(32, 2048));
    std::fs::create_dir_all(cache).map_err(service("Map cache"))?;
    let cache = cache.join("maplibre.db");
    let _drawing = RENDERER
        .lock()
        .map_err(|_| MailError::Invalid("The map renderer is unavailable.".into()))?;
    let extent = mln::LogicalExtent::new(width, height, 1.0);
    let center = mln::LatLng::new(place.latitude, place.longitude);
    let pixels = snapshot(&cache, extent, center, place.zoom, style).map_err(service("Map"))?;
    let image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| MailError::Invalid("The map came back the wrong size.".into()))?;
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(service("Map"))?;
    Ok(png.into_inner())
}

fn snapshot(
    cache: &Path,
    extent: mln::LogicalExtent,
    center: mln::LatLng,
    zoom: u8,
    style: &str,
) -> mln::Result<Vec<u8>> {
    let runtime = mln::RuntimeHandle::create(&mln::RuntimeOptions {
        cache_path: &cache.to_string_lossy(),
        asset_path: "",
    })?;
    let options = mln::MapOptions {
        map_mode: mln::MapMode::Static,
        ..mln::MapOptions::new(extent)
    };
    let (map, ready) = runtime.create_map(&options)?;
    wait(ready)?;
    let device = mln::GraphicsDeviceHandle::create(None)?;
    let (session, attached) = map.attach_graphics_device_texture(
        &device,
        &mln::GraphicsDeviceTextureDescriptor::new(extent),
        &mln::RenderSessionAttachOptions::new(mln::RenderDriverKind::CoreWorker),
    )?;
    wait(attached)?;
    map.discarding().set_style_json(style)?;
    map.discarding().update_camera(&mln::CameraUpdate {
        camera: mln::CameraOptions {
            center: Some(center),
            zoom: Some(f64::from(zoom)),
            ..Default::default()
        },
        ..Default::default()
    })?;
    wait(map.request_still_image()?)?;
    let image = wait(session.read_texture()?)?;
    let row = extent.width as usize * 4;
    let stride = image.info.stride as usize;
    if image.info.width != extent.width
        || image.info.height != extent.height
        || stride < row
        || image.data.len() != stride * extent.height as usize
    {
        return Err(mln::Error::invalid_argument(
            "Unexpected map texture dimensions",
        ));
    }
    if stride == row {
        return Ok(image.data);
    }
    Ok(image
        .data
        .chunks_exact(stride)
        .flat_map(|line| line[..row].iter().copied())
        .collect())
}

fn wait<T>(completion: mln::NativeFuture<T>) -> mln::Result<T> {
    completion
        .wait(Duration::from_secs(30))
        .map_err(|_| mln::Error::invalid_argument("Map timed out"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a GPU and OpenFreeMap"]
    fn maplibre_should_draw_a_street_map_in_both_styles() {
        let cache = std::env::temp_dir().join("better-mail-maplibre-test");
        let place = Place {
            latitude: 52.516275,
            longitude: 13.377704,
            zoom: 16,
        };
        for dark in [false, true] {
            let png = draw(&place, dark, 400, 200, &cache).unwrap();
            let pixels = image::load_from_memory(&png).unwrap().into_rgba8();
            assert_eq!(pixels.dimensions(), (400, 200));
            if let Ok(dir) = std::env::var("MAP_PROOF_DIR") {
                let name = if dark { "dark.png" } else { "light.png" };
                std::fs::write(Path::new(&dir).join(name), &png).unwrap();
            }
        }
    }
}
