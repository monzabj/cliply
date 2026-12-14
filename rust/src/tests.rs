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
