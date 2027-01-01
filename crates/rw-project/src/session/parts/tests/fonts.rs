//! Texts set in a font file of the project: the file goes to the worker with
//! the part, another file is another part, and no font of the machine is used.

use rw_api::{PartFeatureStatus as Status, PartGetIn, PartSketchIn};
use rw_part::worker::BodyFile;

use super::commands::{done, get};
use super::*;

const FONT: &str = "lib/fonts/Inter.ttf";

/// A part with `RW8` on its xy plane, set in `font`.
fn sign(font: &str) -> String {
    let text = format!(
        r#"[[features]]
id = "f2"
name = "Words"
kind = "sketch"
on = {{ plane = "xy" }}
entities = [
  {{ id = "p1", type = "point", at = [0, 0] }},
  {{ id = "t1", type = "text", at = "p1", text = "RW8", height = "10 mm", font = "{font}" }},
]
"#
    );
    part("10 mm", "= params.length", &text)
}

fn put(d: &TempDir, bytes: &[u8]) {
    std::fs::create_dir_all(d.path().join("lib/fonts")).unwrap();
    std::fs::write(d.path().join(FONT), bytes).unwrap();
}

fn sent(cad: &Fake) -> Vec<Vec<BodyFile>> {
    let mut asked = cad.asked.lock().unwrap();
    asked.drain(..).map(|b| b.uses.fonts).collect()
}

/// [`Fake`] checks that every request carries the bytes of what it names.
#[test]
fn a_font_file_travels_with_the_part_and_is_in_its_key() {
    let d = TempDir::new("pf-key");
    fixture_project(d.path());
    put(&d, b"one");
    write(&d, &file("a"), &sign(FONT));
    write(&d, &file("b"), &cut_with("5 mm", "a"));
    write(&d, &file("c"), &plain("5 mm"));
    let cad = Fake::new();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    let one = vec![BodyFile::new(FONT, b"one")];
    // What `b` is cut with is built again there.
    assert_eq!(sent(&cad), [one.clone(), one, vec![]]);
    assert_eq!(get(&mut s, "a").features[1].status, Status::Ok);
    let lock = &disk(&d)[PART_LOCK];
    let digest = BodyFile::new(FONT, b"one").digest;
    assert!(lock.contains(&format!("font:{FONT}#{digest}")), "{lock}");
    assert_true(&d, &s);

    let key = |s: &Session, id: &str| s.model.parts[id].key.clone();
    let (was, rows) = (["a", "b", "c"].map(|id| key(&s, id)), disk(&d));
    let revision = s.project_revision();
    put(&d, b"another one");
    s.sync_from_disk(Origin::Watcher).unwrap();
    assert_ne!(s.project_revision(), revision);
    assert_eq!(status(&s, "a"), PartStatus::Pending);
    assert_eq!(status(&s, "b"), PartStatus::Pending);
    assert_eq!(key(&s, "c"), was[2]);
    s.fill_parts().unwrap();
    assert_ne!(key(&s, "a"), was[0]);
    assert_ne!(key(&s, "b"), was[1]);
    assert_eq!(cad.asked(), ["a", "b"]);
    assert_true(&d, &s);

    // The first file again: nothing is built twice.
    put(&d, b"one");
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.fill_parts().unwrap();
    assert_eq!(key(&s, "a"), was[0]);
    assert_eq!(cad.asked(), [""; 0]);
    assert_eq!(disk(&d)[PART_LOCK], rows[PART_LOCK]);
}

#[test]
fn a_font_that_is_not_in_the_project_is_not_looked_for() {
    let (d, cad, mut s) = project("pf-none", &[("a", sign(FONT))]);
    let p = get(&mut s, "a");
    assert_eq!(p.features[1].status, Status::Failed);
    let why = p.features[1].message.clone().unwrap();
    assert!(why.contains(FONT), "{why}");
    // It is built as soon as the file is there.
    put(&d, b"one");
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.fill_parts().unwrap();
    assert_eq!(cad.asked(), ["a"]);
    assert_eq!(get(&mut s, "a").features[1].status, Status::Ok);
    // One that is not the file the manifest recorded is none.
    s.lib_record(&ctx(), false).unwrap();
    put(&d, b"changed by somebody");
    s.sync_from_disk(Origin::Watcher).unwrap();
    s.fill_parts().unwrap();
    assert_eq!(get(&mut s, "a").features[1].status, Status::Failed);
    s.lib_record(&ctx(), false).unwrap();
    s.fill_parts().unwrap();
    assert_eq!(get(&mut s, "a").features[1].status, Status::Ok);
    assert_true(&d, &s);
}

#[test]
fn a_sketch_and_its_tools_are_asked_about_with_the_font() {
    let (d, cad, mut s) = project("pf-sketch", &[]);
    put(&d, b"one");
    write(&d, &file("a"), &sign(FONT));
    s.sync_from_disk(Origin::Watcher).unwrap();
    let i: PartSketchIn = serde_json::from_value(json!({ "part": "a", "feature": "f2" })).unwrap();
    s.part_sketch(&i).unwrap();
    let ops = json!([{ "op": "sketch_tool", "feature": "Words", "tool":
        { "do": "draw", "shape": "rectangle", "from": [20, 0], "to": [24, 3] } }]);
    done(&mut s, "a", ops);
    let one = BodyFile::new(FONT, b"one");
    let asked = cad.questions();
    let sketches =
        (asked.iter()).filter(|c| matches!(c, Call::SolveSketch(_) | Call::ApplySketchTool(_)));
    let fonts: Vec<_> = sketches.map(Call::fonts).collect();
    assert_eq!(fonts, [vec![&one], vec![&one]]);
    // Without its texts a part needs no font.
    let i = PartGetIn {
        part: "a".into(),
        outline: true,
        ..PartGetIn::default()
    };
    assert!(s.part_get(&i).unwrap().features[1].thread.is_none());
}

/// A STEP file and a font go the same way: a part made with both is asked for
/// with both, and the digest of each is in its key.
#[test]
fn a_part_made_with_a_body_and_a_font_is_sent_both() {
    const BODY: &str = "a file of a cube";
    let d = TempDir::new("pf-body");
    fixture_project(d.path());
    put(&d, b"one");
    let body = rw_part::bodies::path_of("battery");
    std::fs::create_dir_all(d.path().join("lib/bodies")).unwrap();
    write(&d, &body, BODY);
    let cut = r#"[[features]]
id = "f3"
name = "Cut"
kind = "boolean"
operation = "subtract"
target = { body = "a" }
tools = [{ part = "battery" }]
"#;
    write(&d, &file("a"), &format!("{}{cut}", sign(FONT)));
    let cad = Fake::new();
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    assert_eq!(status(&s, "a"), PartStatus::Current);
    let i: PartSketchIn = serde_json::from_value(json!({ "part": "a", "feature": "f2" })).unwrap();
    s.part_sketch(&i).unwrap();

    let both = [
        BodyFile::new("battery", BODY.as_bytes()),
        BodyFile::new(FONT, b"one"),
    ];
    let built = cad.asked.lock().unwrap().remove(0);
    let sent: Vec<BodyFile> = built.uses.files().cloned().collect();
    assert_eq!(sent, both);
    let uses = s.store.lock().parts["a"].uses.clone();
    let [b, f] = &both;
    assert!(uses.contains(&rw_model::parts::uses_body("battery", &b.digest)));
    assert!(uses.contains(&format!("font:{FONT}#{}", f.digest)));

    // Another file of either kind is another part.
    let key = |s: &Session| s.model.parts["a"].key.clone();
    let was = key(&s);
    for (path, now, before) in [(&*body, "another file", BODY), (FONT, "two", "one")] {
        write(&d, path, now);
        s.sync_from_disk(Origin::Watcher).unwrap();
        assert_eq!(status(&s, "a"), PartStatus::Pending);
        assert_ne!(key(&s), was);
        s.fill_parts().unwrap();
        assert_eq!(status(&s, "a"), PartStatus::Current);
        write(&d, path, before);
        s.sync_from_disk(Origin::Watcher).unwrap();
        assert_eq!(key(&s), was);
    }
}

/// A `#` in the name of a file is not the one before the digest.
#[test]
fn two_fonts_alike_up_to_a_sharp_are_both_in_the_key() {
    let d = TempDir::new("pf-sharp");
    fixture_project(d.path());
    let [one, two] = ["lib/fonts/A#1.ttf", "lib/fonts/A#2.ttf"];
    put(&d, b"");
    let set = |font: &str, bytes: &[u8]| std::fs::write(d.path().join(font), bytes).unwrap();
    set(two, b"two");
    let again = sign(one).replace(
        "\n]",
        &format!(
            "\n  {{ id = \"t2\", type = \"text\", at = \"p1\", text = \"A\", height = \"5 mm\", font = \"{two}\" }},\n]"
        ),
    );
    write(&d, &file("a"), &again);
    let cad = Fake::new();
    let mut s = open_with(&d, &cad);
    let mut keys = BTreeSet::new();
    // Without the first, with it, and with another in its place.
    for bytes in [None, Some(b"one"), Some(b"new")] {
        if let Some(b) = bytes {
            set(one, b);
            s.sync_from_disk(Origin::Watcher).unwrap();
        }
        keys.insert(s.model.parts["a"].key.clone());
    }
    assert_eq!(keys.len(), 3, "{keys:?}");
}
