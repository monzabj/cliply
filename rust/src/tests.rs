use super::*;
#[test]
fn targets_follow_devices() {
    let selected = json!({"type":"screen","devicePath":"ABC","width":1920,"height":1080,"idx":0});
    assert!(capture::matches(
        &selected,
        &json!({"type":"screen","devicePath":"abc","idx":1,"width":1366})
    ));
    assert!(!capture::matches(
        &selected,
        &json!({"type":"screen","devicePath":"DEF","idx":0,"width":1920,"height":1080})
    ));
    assert!(!capture::matches(
        &json!({"type":"window","name":"Fortnite"}),
        &json!({"type":"window","name":"Fortnite Beta"})
    ));
}
#[test]
fn preserve_unknown_fields_and_refuse_corruption() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let index = root.join("index.json");
    let legacy = json!({"id":"a","fileName":"old.mp4","unknown":{"extra":true}});
    atomic(&index, &json!([legacy]))?;
    let next = json!({"id":"b","fileName":"second.mp4"});
    commit(root, &next, false)?;
    assert_eq!(read(&index)?[0], legacy);
    assert_eq!(read(&root.join("index.before-rust.json"))?, json!([legacy]));
    fs::write(&index, "broken")?;
    assert!(commit(root, &next, true).is_err());
    assert_eq!(fs::read_to_string(index)?, "broken");
    assert!(file(root, &json!({"fileName":"../outside.mp4"}), "fileName").is_err());
    Ok(())
}
fn pattern(path: &Path) -> Result<()> {
    ff_run(
        ff().args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(path),
    )
}
#[test]
fn import_and_restore() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let medal = tempfile::tempdir()?;
    let source = medal.path().join("Jugá.mp4");
    pattern(&source)?;
    let bytes = fs::read(&source)?;
    assert_eq!(import(root, medal.path())?, 1);
    fs::copy(&source, medal.path().join("renamed.mp4"))?;
    assert_eq!(import(root, medal.path())?, 0);
    let mut row = list(root)?.remove(0);
    let path = file(root, &row, "fileName")?;
    let frames = json!({"frames":[{"t":0,"state":{"keys":[87],"pads":[]}},{"t":900,"state":{"keys":[65],"pads":[]}}]});
    let input = root.join("teclas.inputs.json");
    atomic(&input, &frames)?;
    row["inputsFile"] = json!("teclas.inputs.json");
    row["mix"]["game"] = json!(0.25);
    let mut map = inputs::Map::new(root, &row);
    map.show = true;
    assert_eq!(map.index(0.4), 1);
    assert_eq!(map.index(1.1), 2);
    player::edit(root, row, map, 0.3, 1.3, "save")?;
    let row = list(root)?.remove(0);
    assert_eq!(fs::read(original(root, &row)?)?, bytes);
    assert!((probe(&path)?.0 - 1.).abs() < 0.12);
    let map = inputs::Map::new(root, &row);
    assert!(map.show);
    player::edit(root, row, map, 0.1, 1.6, "save")?;
    let row = list(root)?.remove(0);
    assert!((probe(&path)?.0 - 1.5).abs() < 0.12);
    let map = inputs::Map::new(root, &row);
    player::edit(root, row, map, 0., 2., "restore")?;
    assert_eq!(fs::read(path)?, bytes);
    assert_eq!(fs::read(source)?, bytes);
    assert_eq!(read(&input)?, frames);
    assert!(list(root)?[0]["savedEdit"].is_null());
    Ok(())
}
#[test]
fn decode_seek() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("clip.mp4");
    pattern(&src)?;
    let (tx, rx) = bounded(1);
    video::decode(&src, 1.0, [320, 180], false, &Default::default(), &tx)?;
    let (time, data) = rx.recv()?;
    assert!((time - 1.).abs() < 0.05);
    assert_eq!(data.len(), 320 * 180 * 3 / 2);
    Ok(())
}
#[test]
fn isolated_audio_and_mute_survive_an_edit() -> Result<()> {
    let work = tempfile::tempdir()?;
    let dir = work.path();
    let src = dir.join("audio.mp4");
    pattern(&src)?;
    // Distinct stereo PCM fixtures. The test does not open real endpoints.
    for (name, hz) in [("mic", 220), ("app-900001", 440), ("app-900002", 880)] {
        ff_run(
            ff().args([
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency={hz}:duration=2"),
                "-ar",
                "48000",
                "-ac",
                "2",
                "-f",
                "s16le",
            ])
            .arg(dir.join(format!("{name}.pcm"))),
        )?;
    }
    let mut row = media(&src, 2., &json!({}))?;
    audio::save(dir, &src, 2., &mut row)?;
    assert_eq!(items(&row["audioApps"]).len(), 2);
    let sidecars = medialist(dir, &row)?;
    assert_eq!(sidecars.len(), 4);
    let original = sidecars
        .iter()
        .map(fs::read)
        .collect::<std::io::Result<Vec<_>>>()?;
    row["mix"] = json!({"game":1,"micMuted":true,"apps":{"app-900002":{"muted":true}}});
    let map = inputs::Map::new(dir, &row);
    commit(dir, &row, false)?;
    player::edit(dir, row, map, 0., 1.5, "save")?;
    let pcm = ff()
        .arg("-i")
        .arg(&src)
        .args([
            "-map", "0:a:0", "-ar", "48000", "-ac", "1", "-f", "s16le", "pipe:1",
        ])
        .output()?;
    assert!(pcm.status.success());
    let amplitude = |hz: f64| {
        let mut re = 0.;
        let mut im = 0.;
        for (i, v) in pcm.stdout.as_chunks::<2>().0.iter().enumerate() {
            let phase = std::f64::consts::TAU * hz * i as f64 / 48000.;
            let s = i16::from_le_bytes(*v) as f64;
            re += s * phase.cos();
            im += s * phase.sin();
        }
        re.hypot(im)
    };
    assert!(amplitude(440.) > 100. * amplitude(880.));
    assert!(amplitude(440.) > 100. * amplitude(220.));
    for (path, old) in sidecars.iter().zip(&original).skip(1) {
        assert_eq!(&fs::read(path)?, old)
    }
    let row = list(dir)?.remove(0);
    let map = inputs::Map::new(dir, &row);
    player::edit(dir, row, map, 0., 2., "restore")?;
    assert_eq!(fs::read(&src)?, original[0]);
    Ok(())
}
#[test]
#[ignore = "requires CLIPPER_TEST_DATA with a copy of both indexes"]
fn read_existing_indexes() -> Result<()> {
    let dir =
        PathBuf::from(std::env::var_os("CLIPPER_TEST_DATA").context("Falta el perfil de prueba")?);
    let rows = list(&dir)?;
    let videos = rows.iter().filter(|r| r["kind"] != "shot").count();
    let mut paths = 0;
    for row in &rows {
        paths += medialist(&dir, row)?.len();
    }
    println!(
        "{} videos, {} imágenes, {} archivos referenciados",
        videos,
        rows.len() - videos,
        paths
    );
    Ok(())
}
#[test]
#[ignore = "requires a live display and NVENC, captures only to a temporary folder"]
fn continuous_and_clip() -> Result<()> {
    ensure!(
        std::env::var_os("CLIPPER_TEST_DATA").is_some(),
        "Set a test profile first"
    );
    let work = tempfile::tempdir()?;
    let base = work.path();
    let separate = base.join("recordings");
    let source = capture::screens()
        .into_iter()
        .find(|s| s["idx"] == 0)
        .context("No display")?;
    let config = json!({"fps":60,"videoBitrateMbps":12});
    let ring = capture::Feed::spawn(&source, &config, 10, 0, false)?;
    let recording = capture::Feed::spawn(&source, &config, 10, 0, true)?;
    thread::sleep(Duration::from_secs(4));
    let at = recording.seconds();
    assert!(at > 1.);
    let (tx, rx) = bounded(1);
    ring.clip(
        2.,
        base.to_owned(),
        Default::default(),
        Default::default(),
        tx,
    )?;
    let result = rx.recv_timeout(Duration::from_secs(10))?;
    ensure!(result.starts_with("Clip guardado"), "{}", result);
    thread::sleep(Duration::from_secs(2));
    ensure!(recording.seconds() > at + 1., "Recording interrupted");
    recording.stop(
        base.to_owned(),
        separate.clone(),
        "Sesión ñ".to_owned(),
        vec![json!({"id":"test","label":"Test","timeSec":at})],
    )?;
    let all = list(base)?;
    assert_eq!(all.len(), 2);
    let long = all.iter().find(|r| r["recording"] == true).unwrap();
    assert_eq!(file(base, long, "fileName")?, separate.join("Sesión ñ.mp4"));
    assert_eq!(
        read(&file(base, long, "markerFile")?)?["markers"][0]["timeSec"],
        json!(at)
    );
    for r in all {
        let path = file(base, &r, "fileName")?;
        ff_run(
            ff().args(["-xerror", "-i"])
                .arg(path)
                .args(["-f", "null", "-"]),
        )?;
    }
    Ok(())
}
#[test]
fn medal_scan_separates_images_and_deduplicates_roots() -> Result<()> {
    let source = tempfile::tempdir()?;
    let base = tempfile::tempdir()?;
    let game = source.path().join("Game");
    fs::create_dir(&game)?;
    pattern(&game.join("clip.mp4"))?;
    image::RgbImage::new(32, 32).save(game.join("shot.png"))?;
    let roots = vec![source.path().to_path_buf(), game.clone()];
    let clips = scan_medal(base.path(), &roots, false)?;
    assert_eq!(clips.files.len(), 1);
    assert_eq!(clips.shots, 0);
    let all = scan_medal(base.path(), &roots, true)?;
    assert_eq!((all.files.len(), all.shots), (2, 1));
    assert_eq!(import_medal(base.path(), all, false)?, 2);
    assert_eq!(scan_medal(base.path(), &roots, true)?.duplicates, 2);
    assert!(game.join("clip.mp4").is_file());
    Ok(())
}
