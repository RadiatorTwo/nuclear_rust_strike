use nstrike::settings::{parse, render, FrameRate, Settings};

#[test]
fn written_file_reads_back() {
    let all = [
        Settings::default(),
        Settings { window: Some((1920, 1080)), fullscreen: true, frame_rate: FrameRate::Fps(144), vsync: false, msaa: 8, texture_filter: 0, widescreen: false, ambient_occlusion: false, dynamic_lights: false, shadows: false, shadow_quality: nstrike::settings::ShadowQuality::Ultra, bloom: false, heat_shimmer: false, depth_buffer: false, lit_smoke: false, particles: false, show_fps: true, sun_light: 0, sun_tint: 100, water_glint: 30, haze: 0, contrast: 135, saturation: 90, sun_light_on: false, sun_tint_on: true, water_glint_on: false, haze_on: true, contrast_on: false, saturation_on: true },
        Settings { frame_rate: FrameRate::Unlimited, ..Settings::default() },
    ];
    for s in all {
        let mut warnings = Vec::new();
        assert_eq!(parse(&render(&s), |w| warnings.push(w)), s);
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}

#[test]
fn wrong_values_keep_defaults() {
    let mut warnings = Vec::new();
    let s = parse("msaa = 3\nwindow = big\nspeed = 2\nnonsense\nfullscreen = true # own comment\n", |w| warnings.push(w));
    assert_eq!(s, Settings { fullscreen: true, ..Settings::default() });
    assert_eq!(warnings.len(), 4, "{warnings:?}");
}
