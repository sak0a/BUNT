use std::io::{Read, Write};
use std::net::TcpListener;

use serde_json::{Value, json};

use super::*;
use crate::testing::{Test, ctx};
use crate::themes::png_of;

fn known(test: &Test) -> Value {
    test.facts()["backdrops"].clone()
}

fn run(test: &Test, name: &str, value: Value) -> Reply {
    action(&test.ctx, name, value)
}

fn key(reply: Reply) -> String {
    match reply {
        Err(Refusal::Failed { lines }) => lines[0].key.clone(),
        other => panic!("{other:?}"),
    }
}

/// Answers one request with this.
fn server(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/view.png", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 2048]);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(&[head.as_bytes(), &body].concat());
    });
    address
}

#[test]
fn the_bundled_picture_needs_no_file_and_no_download() {
    let test = ctx("backdrops-new");
    boot(&test.ctx);
    let facts = known(&test);
    assert_eq!(facts["picked"], bundled());
    assert_eq!(facts["saved"], json!([bundled()]));
    assert_eq!(facts["colors"], Value::Null);
    assert_eq!(test.facts()["backdrop"], Value::Null);
    run(&test, "pick", json!({ "id": bundled() })).unwrap();
}

#[test]
fn a_photograph_that_cannot_be_downloaded_leaves_the_one_before() {
    let test = ctx("backdrops-offline");
    let id = add(&test.ctx, "Mine", &png_of(20, 10, 0)).unwrap();
    // Tests ask nobody but their own server.
    let photo = &PHOTOS[1].id;
    assert_eq!(
        key(run(&test, "pick", json!({ "id": photo }))),
        "backdrops.offline"
    );
    assert_eq!(known(&test)["picked"], id.as_str());
    for wrong in ["", "../x", "own-0000000000000000", "nothing"] {
        assert_eq!(
            key(run(&test, "pick", json!({ "id": wrong }))),
            "backdrops.gone",
            "{wrong}"
        );
    }
    // Once its file is there no download is needed.
    Folder::of(&test.install)
        .add(photo, &png_of(9, 9, 0))
        .unwrap();
    run(&test, "pick", json!({ "id": photo })).unwrap();
    assert_eq!(known(&test)["picked"], photo.as_str());
    assert_eq!(test.facts()["backdrop"]["id"], photo.as_str());
}

#[test]
fn a_link_becomes_a_picture_of_the_players_once() {
    let test = ctx("backdrops-link");
    for _ in 0..2 {
        let url = server(png_of(30, 20, 0));
        run(&test, "link", json!({ "url": url })).unwrap();
    }
    let facts = known(&test);
    let own = facts["own"].as_array().unwrap();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0]["name"], "view");
    assert_eq!(facts["picked"], own[0]["id"]);
    let wrong = server(b"no picture".to_vec());
    assert_eq!(
        key(run(&test, "link", json!({ "url": wrong }))),
        "backdrops.other"
    );
    let huge = server(vec![0; crate::themes::LARGEST_IMAGE + 1]);
    assert_eq!(
        key(run(&test, "link", json!({ "url": huge }))),
        "backdrops.large"
    );
    for bad in ["http://example.com/a.png", "file:///etc/passwd", "x"] {
        assert_eq!(
            key(run(&test, "link", json!({ "url": bad }))),
            "backdrops.linkBad"
        );
    }
    assert_eq!(known(&test)["picked"], own[0]["id"]);
}

#[test]
fn a_removed_picture_goes_with_its_file_and_a_photograph_cannot_be_removed() {
    let test = ctx("backdrops-remove");
    let id = add(&test.ctx, "A\u{202e}B\n", &png_of(20, 10, 0)).unwrap();
    assert_eq!(known(&test)["own"][0]["name"], "AB");
    assert_eq!(
        key(run(&test, "remove", json!({ "id": bundled() }))),
        "backdrops.gone"
    );
    run(&test, "remove", json!({ "id": id })).unwrap();
    assert!(!Folder::of(&test.install).has(&id));
    let facts = known(&test);
    assert_eq!(facts["picked"], bundled());
    assert_eq!(facts["own"], json!([]));
}

#[test]
fn a_retired_photograph_falls_back_to_ocean_drive_even_if_it_was_cached() {
    let test = ctx("backdrops-retired");
    let folder = Folder::of(&test.install);
    for id in ["electric-blue", "neon-rain"] {
        folder.add(id, &png_of(9, 9, 0)).unwrap();
        let kept = Kept {
            picked: id.to_owned(),
            ..Kept::default()
        };
        folder.keep(&kept).unwrap();

        boot(&test.ctx);

        let facts = known(&test);
        assert_eq!(facts["picked"], bundled());
        assert_eq!(facts["saved"], json!([bundled()]));
        assert_eq!(test.facts()["backdrop"], Value::Null);
        assert_eq!(
            key(run(&test, "pick", json!({ "id": id }))),
            "backdrops.gone"
        );
    }
}

#[test]
fn choices_stay_and_a_broken_file_or_a_lost_picture_gives_the_default() {
    let test = ctx("backdrops-kept");
    let id = add(&test.ctx, "Mine", &png_of(20, 10, 0)).unwrap();
    let set = json!({ "glass": 200, "blur": 30, "colors": "theme" });
    run(&test, "set", set).unwrap();
    let tones = json!({ "accent": "#aabbcc", "accent2": "#aabbcc", "base": "#101010", "peak": 0.5, "spark": 1 });
    let thumb = "data:image/png;base64,";
    let bad = json!({ "id": id, "look": { "thumb": thumb, "tones": tones } });
    assert_eq!(run(&test, "describe", bad), Err(Refusal::Unknown));
    let thumb = crate::themes::image(&png_of(4, 4, 0)).ok().unwrap();
    let good = json!({ "id": id, "look": { "thumb": thumb, "tones": tones } });
    run(&test, "describe", good).unwrap();
    let kept = Folder::of(&test.install).kept().unwrap();
    assert_eq!((kept.glass, kept.blur, kept.brightness), (100, 30, 100));
    assert_eq!(kept.colors, Some(Colors::Theme));
    assert!(kept.own[0].look.is_some());

    Folder::of(&test.install).remove(&id).unwrap();
    boot(&test.ctx);
    assert_eq!(known(&test)["picked"], bundled());
    assert_eq!(known(&test)["glass"], 100);
    run(&test, "reset", Value::Null).unwrap();
    assert_eq!(known(&test)["glass"], 25);
    test.file("local/jaxe/backgrounds/backgrounds.json", "{ no");
    boot(&test.ctx);
    assert_eq!(known(&test)["brightness"], 100);
}

#[test]
fn every_photograph_has_its_own_id_and_a_secure_address() {
    let mut ids: Vec<_> = PHOTOS.iter().map(|photo| photo.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), PHOTOS.len());
    for Photo { id, url, page } in PHOTOS.iter() {
        assert!(id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
        assert!(url.starts_with("https://images.unsplash.com/photo-"));
        assert!(page.starts_with("https://unsplash.com/photos/"));
    }
}
