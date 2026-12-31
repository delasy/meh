use super::*;
use meh_client::{files::LARGEST_WORDS, link::stub_gateway::Says};
use meh_link::{
    api::{
        ErrorCode, Index,
        spaces::{SpaceEntry, SpaceFiles, SpaceIconOverride},
    },
    client::ClientError,
    shared::ProjectIconOverride,
};

const BRIEF: &str = "space/brief";
const MEMORY: &str = "space/memory";
const FILES: &str = "space/files";
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nhi";

struct Visit {
    bench: Bench,
    done: UnboundedReceiver<Done>,
    mock: Mock,
    index: Index,
    heard: Vec<Value>,
}

fn visit() -> Visit {
    let mut bench = bench();
    let mock = Mock::new(Scenario::Spaces, Pacing::Instant);
    let link = mock.link(bench.actor.runtime.clone());
    let index = bench.actor.runtime.block_on(link.index());
    let index = index.expect("an index");
    bench.actor.news = Some(link.follow());
    bench.actor.board.connects(link);
    let (done, finished) = unbounded_channel();
    bench.actor.done = done;
    let mut its = Visit {
        bench,
        done: finished,
        mock,
        index: index.clone(),
        heard: vec![],
    };
    its.told(index);
    its.bench.is_ready();
    its.ask(json!({"ask": "in_front"}));
    its
}

impl Visit {
    fn told(&mut self, index: Index) {
        let index = Box::new(index);
        self.bench.actor.told(Told::News(News::All { index }));
        self.draws();
    }

    fn marks_spaces_deleting(&mut self, deleting: bool) {
        let mut index = (*self.bench.actor.board.index).clone();
        for space in index.spaces.values_mut() {
            space.deleting = deleting;
        }
        self.told(index);
    }

    fn draws(&mut self) {
        self.bench.actor.settle();
        self.bench.actor.flush();
        self.heard.extend(self.bench.heard());
    }

    fn ask(&mut self, ask: Value) {
        self.bench.ask(ask);
        self.draws();
    }

    fn until(&mut self, is_it: impl Fn(&Value) -> bool) -> Value {
        loop {
            if let Some(at) = self.heard.iter().position(&is_it) {
                return self.heard.drain(..=at).next_back().expect("it's there");
            }
            let actor = &mut self.bench.actor;
            let (happened, done) = (&mut self.bench.happened, &mut self.done);
            let (news, large) = (actor.news.as_mut(), comes(actor.large.as_mut()));
            let next = async {
                tokio::select! {
                    it = happened.recv() => (it, None, None, None),
                    it = done.recv() => (None, it, None, None),
                    it = super::super::next(news) => (None, None, it, None),
                    it = large => (None, None, None, Some(it)),
                }
            };
            let next = self.bench._runtime.block_on(meh_testing::soon(next));
            let (happened, done, told, large) = next;
            let actor = &mut self.bench.actor;
            happened.into_iter().for_each(|it| actor.happened(it));
            done.into_iter().for_each(|it| actor.finished(it));
            told.into_iter().for_each(|it| actor.told(it));
            large
                .into_iter()
                .for_each(|it| actor.came_for_the_panel(it));
            self.draws();
        }
    }

    fn view(&mut self) -> Value {
        self.bench.actor.dirty = true;
        self.draws();
        let views = self.heard.iter().rev();
        let mut views = views.filter(|said| said["heard"] == "view");
        views.next().expect("a view").clone()
    }

    fn rows(&mut self, group: &str) -> Vec<Value> {
        let view = self.view();
        let mut sections = view["sections"].as_array().expect("sections").iter();
        let section = sections.find(|section| section["group"] == group);
        let rows = section.and_then(|section| section["rows"].as_array().cloned());
        rows.unwrap_or_default()
    }

    fn threads(&mut self, group: &str) -> Vec<Value> {
        let rows = self.rows(group).into_iter();
        rows.map(|row| row["thread"].clone()).collect()
    }

    fn space(&self, name: &str) -> ThreadId {
        let mut all = self.index.spaces.values();
        all.find(|its| its.name == name).expect("a space").thread_id
    }

    fn row(&mut self, name: &str) -> Value {
        let view = self.view();
        let of_spaces = &view["sections"][0];
        assert_eq!(of_spaces["group"], "spaces");
        let mut rows = of_spaces["rows"].as_array().expect("rows").iter();
        let row = rows.find(|row| row["title"] == name);
        row.expect("a row").clone()
    }

    fn opens(&mut self, name: &str) -> ThreadId {
        let thread = self.space(name);
        self.ask(json!({"ask": "open", "thread": thread}));
        thread
    }

    fn overview(&mut self, name: &str) -> Value {
        let thread = self.space(name);
        self.heard.clear();
        self.ask(json!({"ask": "list", "thread": thread}));
        let said =
            self.until(|said| said["heard"] == "overview" && said["thread"] == json!(thread));
        self.ask(json!({"ask": "list_away"}));
        said
    }

    fn overview_until(&mut self, name: &str, is_ready: impl Fn(&Value) -> bool) -> Value {
        let thread = self.space(name);
        self.heard.clear();
        self.ask(json!({"ask": "list", "thread": thread}));
        let said = self.until(|said| {
            said["heard"] == "overview" && said["thread"] == json!(thread) && is_ready(said)
        });
        self.ask(json!({"ask": "list_away"}));
        said
    }

    fn looks(&mut self, name: &str, panel: &str, at: Option<&str>) -> Value {
        let at = at.map_or_else(String::new, |path| json!(path).to_string());
        let thread = self.space(name);
        self.heard.clear();
        self.ask(json!({"ask": "look", "thread": thread, "panel": panel, "at": at}));
        self.until(|said| {
            let is_it = said["heard"] == "look" && said["panel"] == panel && said["at"] == at;
            let is_now = said["waits"] == false && !said["view"].is_null();
            is_it && (is_now || !said["trouble"].is_null())
        })
    }

    fn files_are(
        &mut self,
        answers: impl Fn(&str) -> Result<SpaceFiles, ClientError> + Send + 'static,
    ) {
        let says = Says::with(move |name, body| match name {
            "GetSpaceFiles" => {
                answers(body["path"].as_str().unwrap_or_default()).map(|it| json!(it))
            }
            _ => Ok(Value::Null),
        });
        let runtime = self.bench.actor.runtime.clone();
        let within = runtime.enter();
        self.bench.actor.news = None;
        self.bench.actor.board.connects(says.link());
        drop(within);
        self.told(self.index.clone());
    }

    fn found(&mut self, typed: &str) -> Vec<Value> {
        self.heard.clear();
        self.ask(json!({"ask": "jump", "typed": typed}));
        let said = self.until(|said| said["heard"] == "found");
        let groups = said["groups"].as_array().expect("groups").iter();
        let rows = groups.flat_map(|group| group["found"].as_array().expect("rows"));
        rows.cloned().collect()
    }
}

fn names(all: &Value) -> Vec<&str> {
    let all = all.as_array().expect("rows").iter();
    all.map(|it| it["name"].as_str().expect("a name")).collect()
}

#[test]
fn deleting_spaces_hide_everything_of_a_space() {
    let mut its = visit();
    let (home, launch) = (its.space("Home"), its.space("Launch"));
    let view = its.view();
    assert_eq!(view["sections"][0]["group"], "spaces");
    assert!(!view["threads"][home.to_string()].is_null());
    let is_home = |row: &Value| row["title"] == "Home";
    assert!(its.found("home").iter().any(is_home));

    its.opens("Home");
    its.heard.clear();
    its.marks_spaces_deleting(true);
    let left = json!({"heard": "left", "project": null});
    assert!(its.heard.contains(&left), "an open Space closes");
    assert_eq!(its.bench.actor.page.thread(), None);

    let view = its.view();
    let sections = view["sections"].as_array().expect("sections");
    assert!(sections.iter().all(|section| section["group"] != "spaces"));
    let rows = sections
        .iter()
        .flat_map(|its| its["rows"].as_array().expect("rows"));
    assert!(
        rows.clone()
            .all(|row| row["project_icon"]["kind"] != "space")
    );
    let threads = view["threads"].as_object().expect("threads");
    for thread in its.index.spaces.values().map(|its| its.thread_id) {
        assert!(!threads.contains_key(&thread.to_string()));
    }
    assert!(threads.values().all(|thread| thread["space"].is_null()));
    assert!(
        threads
            .values()
            .all(|thread| thread["parent"] != json!(launch))
    );
    assert!(!its.found("home").iter().any(is_home));

    its.marks_spaces_deleting(false);
    assert_eq!(its.view()["sections"][0]["group"], "spaces");
}

#[test]
fn a_folded_section_hides_its_rows_and_says_what_waits_in_them() {
    let mut its = visit();
    let launch = its.space("Launch");
    let mut index = its.index.clone();
    let listed = index.threads.get_mut(&launch).expect("a thread");
    listed.changes(|its| its.question = Some(QuestionId::made_at(1)));
    its.told(index);

    let section = its.view()["sections"][0].clone();
    assert_eq!(section["name"], "Spaces");
    assert_eq!(section["folded"], false);
    assert_eq!(section["hides"], Value::Null);

    its.ask(json!({"ask": "folded_sections", "sections": ["spaces", "unknown"]}));
    let section = its.view()["sections"][0].clone();
    assert_eq!(section["folded"], true);
    assert_eq!(section["rows"], json!([]));
    assert_eq!(section["hides"]["state"], "needs_you");

    its.ask(json!({"ask": "folded_sections", "sections": []}));
    assert_ne!(its.view()["sections"][0]["rows"], json!([]));
}

#[test]
fn a_space_you_left_open_isnt_opened_again_while_theyre_hidden() {
    let mut its = visit();
    let home = its.opens("Home");
    its.ask(json!({"ask": "in_back"}));
    assert_eq!(its.view()["last"]["thread"], json!(home));
    its.marks_spaces_deleting(true);
    assert_eq!(its.view()["last"]["thread"], Value::Null);
}

#[test]
fn a_space_row_has_a_round_icon_and_what_happens_below_it() {
    let mut its = visit();
    let home = its.row("Home");
    let icon = &home["project_icon"];
    assert_eq!(
        (&icon["kind"], &icon["glyph"]),
        (&json!("space"), &json!("house"))
    );
    assert!(
        home["aloud"]
            .as_str()
            .expect("words")
            .starts_with("Home, space")
    );
    let monogram = its.row("Research")["project_icon"].clone();
    assert_eq!(
        (&monogram["label"], &monogram["glyph"]),
        (&json!("R"), &Value::Null)
    );
    assert_eq!(its.row("Launch")["state"], json!("working"));
    let old = its.row("Old laptop");
    assert_eq!(old["detail"], "unavailable");
    assert!(
        old["aloud"]
            .as_str()
            .expect("words")
            .ends_with(", space, unavailable")
    );

    let mut index = its.index.clone();
    let mut children = index.threads.values_mut();
    let launch = its.space("Launch");
    let child = children.find(|listed| listed.summary.parent == Some(launch));
    child.expect("a subthread").changes(|summary| {
        summary.question = Some(QuestionId::made_at(1));
        summary.said = Some("Which photo?".into());
    });
    its.told(index);
    let launch = its.row("Launch");
    assert_eq!(
        (&launch["state"], &launch["for_you"]),
        (&json!("needs_you"), &json!(true))
    );
    assert_eq!(launch["asks"], "Which photo?");
}

#[test]
fn a_space_icon_is_an_image_a_known_glyph_or_a_monogram_in_one_of_six_tints() {
    let mut its = visit();
    let home = its.space("Home");
    let mut is = |glyph: Option<&str>, image: Option<&str>| {
        let image = image.map(|sum| meh_link::icons::Icon {
            sum: sum.into(),
            fades_on_dark: true,
            fades_on_light: false,
        });
        let base = ProjectIconOverride {
            image,
            ..ProjectIconOverride::default()
        };
        let icon = SpaceIconOverride {
            glyph: glyph.map(str::to_owned),
            base,
        };
        let mut index = its.index.clone();
        let mut all = index.spaces.values_mut();
        all.find(|its| its.thread_id == home).expect("home").icon = Some(icon);
        its.told(index);
        its.row("Home")["project_icon"].clone()
    };
    for glyph in meh_link::api::spaces::GLYPHS {
        let icon = is(Some(glyph), None);
        assert_eq!(icon["glyph"], glyph);
        assert!(icon["tint"].as_u64().expect("a tint") < 6);
    }
    let odd = is(Some("skull"), None);
    assert_eq!((&odd["glyph"], &odd["label"]), (&Value::Null, &json!("H")));
    let image = is(None, Some("abc"));
    assert_eq!(
        (
            &image["image_sum"],
            &image["fades_on_dark"],
            &image["fades_on_light"]
        ),
        (&json!("abc"), &json!(true), &json!(false))
    );
}

#[test]
fn a_space_says_where_it_is_and_a_child_leads_back_to_it() {
    let mut its = visit();
    let launch = its.space("Launch");
    let pantry = its.space("Pantry");
    let view = its.view();
    let info = &view["threads"][launch.to_string()];
    assert_eq!(info["space"]["where"], "studio · acme-api, acme-web");
    assert_eq!(info["space"]["device_name"], "studio");
    assert!(!info["space"]["device_icon"].as_str().unwrap().is_empty());
    assert_eq!(info["space"]["device_state"], "Online");
    assert_eq!(info["space"]["online"], true);
    assert!(!info["profile_name"].as_str().unwrap().is_empty());
    assert!(!info["profile_icon"].as_str().unwrap().is_empty());
    assert_eq!(
        (&info["project"], &info["project_name"]),
        (&json!(""), &json!("Space"))
    );
    assert_eq!(info["project_tile"]["glyph"], "rocket");
    assert_eq!(info["space"]["has_begun"], true);
    assert_eq!(info["space"]["picks_its_model"], false);

    let away = &view["threads"][pantry.to_string()];
    assert_eq!(away["space"]["online"], false);
    assert_eq!(away["space"]["device_state"], "Offline");

    let mut threads = view["threads"].as_object().expect("threads").values();
    let child = threads.find(|its| its["parent"] == json!(launch));
    let child = child.expect("a subthread");
    assert_eq!(
        (&child["parent_title"], &child["space"]),
        (&json!("Launch"), &Value::Null)
    );
    assert_eq!(child["top"], json!(launch));
}

#[test]
fn an_empty_space_picks_its_profile_and_model_and_begins_with_a_message() {
    let mut its = visit();
    let research = its.opens("Research");
    its.until(|said| said["heard"] == "waiting" && said["waiting"] == "no");
    let info = its.view()["threads"][research.to_string()].clone();
    assert_eq!(info["prompt"], "What should we work on?");
    assert_eq!(
        (
            &info["space"]["has_begun"],
            &info["space"]["picks_its_model"]
        ),
        (&json!(false), &json!(true))
    );
    let menu = |its: &mut Visit| {
        its.bench.actor.models = Default::default();
        its.bench.actor.dirty = true;
        its.heard.clear();
        its.draws();
        let said = its.until(|said| said["heard"] == "models");
        let at = said["threads"][research.to_string()]
            .as_u64()
            .expect("a menu");
        said["menus"][at as usize].clone()
    };
    let before = menu(&mut its);
    let profiles = before["lists"][0].clone();
    assert_eq!(profiles["name"], "Profile");
    let mut rows = profiles["rows"].as_array().expect("profiles").iter();
    let other = rows.find(|row| row["is_chosen"] == false && !row["pick"].is_null());
    let other = other.expect("another profile")["pick"].clone();
    its.ask(json!({"ask": "pick", "thread": research, "pick": other}));
    let after = menu(&mut its);
    let mut rows = after["lists"][0]["rows"]
        .as_array()
        .expect("profiles")
        .iter();
    let chosen = rows
        .find(|row| row["is_chosen"] == true)
        .expect("one is chosen");
    assert_eq!(chosen["pick"], other);
    let model = after["rows"].as_array().expect("models").iter();
    let model = model
        .map(|row| &row["pick"])
        .next_back()
        .expect("a model")
        .clone();
    its.ask(json!({"ask": "pick", "thread": research, "pick": model}));
    let (_, start) = its
        .bench
        .actor
        .board
        .space_start(research)
        .expect("a start");
    assert_eq!(json!(start.profile), other["profile"]);

    its.bench.say(research, "Find a mattress");
    let begun = |said: &Value| {
        said["heard"] == "view"
            && said["threads"][research.to_string()]["space"]["has_begun"] == true
    };
    let view = its.until(begun);
    let info = &view["threads"][research.to_string()];
    assert_eq!(info["space"]["picks_its_model"], false);
    assert!(its.mock.threads().contains(&research), "the gateway has it");
    let index = its.bench.actor.runtime.block_on(async {
        let link = its.bench.actor.board.link.clone().expect("a link");
        link.index().await.expect("an index")
    });
    let summary = &index.threads[&research].summary;
    assert_eq!(json!(summary.profile), other["profile"]);
    assert_eq!(json!(summary.choice), model["choice"]);
}

#[test]
fn an_empty_space_without_a_profile_keeps_what_you_typed_and_says_why() {
    let mut its = visit();
    let mut index = its.index.clone();
    index.state.profiles.clear();
    its.told(index);
    let research = its.opens("Research");
    let info = its.view()["threads"][research.to_string()].clone();
    let notice = info["space"]["notice"]
        .as_str()
        .expect("a notice")
        .to_owned();
    its.heard.clear();
    its.bench.say(research, "Find a mattress");
    its.draws();
    let mut replies = its.heard.iter().filter(|said| said["heard"] == "reply");
    let refused = replies
        .find(|said| !said["error"].is_null())
        .expect("a refusal");
    assert_eq!(refused["error"], notice);
    assert_eq!(
        its.bench.typed(&research.to_string()),
        Some("Find a mattress")
    );
    assert!(its.bench.actor.board.space_start(research).is_some());
}

#[test]
fn an_unavailable_space_says_so_and_takes_no_message() {
    let mut its = visit();
    let old = its.opens("Old laptop");
    let info = its.view()["threads"][old.to_string()].clone();
    let why = info["space"]["unavailable"].as_str().expect("why");
    assert!(why.contains("atlas") || why.contains("folder"), "{why}");
    assert_eq!(info["space"]["picks_its_model"], false);
    its.heard.clear();
    its.bench.say(old, "Anyone there?");
    its.draws();
    let refused = |said: &Value| said["heard"] == "reply" && !said["error"].is_null();
    assert!(its.heard.iter().any(refused), "{:?}", its.heard);
}

#[test]
fn the_brief_is_read_from_the_gateway_even_while_its_device_is_away() {
    let mut its = visit();
    let brief = its.looks("Old laptop", BRIEF, None);
    assert_eq!(brief["title"], "Brief");
    assert_eq!(brief["view"]["view"], "markdown");
    assert_eq!(brief["view"]["text"], "What's still on the old laptop.");
    assert_eq!(
        brief["view"]["blocks"],
        json!([{"kind": "paragraph", "runs": [{"text": "What's still on the old laptop."}]}])
    );
    let none = its.looks("Pantry", BRIEF, None);
    assert_eq!(none["view"]["view"], "nothing");
    assert!(
        none["view"]
            .to_string()
            .contains("Manage this Space on your computer.")
    );
}

#[test]
fn memory_is_live_or_says_how_old_it_is_and_never_looks_empty_when_its_unknown() {
    let mut its = visit();
    let live = its.looks("Home", MEMORY, None);
    assert_eq!(live["view"]["view"], "markdown");
    assert!(
        live["view"]["text"]
            .as_str()
            .expect("words")
            .starts_with("# House")
    );
    assert_eq!(live["view"]["blocks"][0]["kind"], "heading");
    assert_eq!(live["view"]["blocks"][0]["level"], 1);
    assert_eq!(live["view"]["blocks"][0]["runs"][0]["text"], "House");
    assert_eq!(live["view"]["blocks"][1]["kind"], "list");
    assert_eq!(live["view"]["blocks"][1]["ordered"], false);

    let snapshot = its.looks("Old laptop", MEMORY, None);
    let parts = snapshot["view"]["children"].as_array().expect("parts");
    assert_eq!(parts[0]["view"], "quiet");
    let note = parts[0]["text"].as_str().expect("a note");
    assert!(note.contains("As of 12 minutes ago"), "{note}");
    assert!(
        parts[1]["text"]
            .as_str()
            .expect("words")
            .contains("backup drive")
    );

    let unknown = its.looks("Pantry", MEMORY, None);
    let view = unknown["view"].to_string();
    assert!(!view.contains("Nothing in MEMORY.md yet"), "{view}");
    assert!(view.contains("offline") || view.contains("away"), "{view}");
}

fn entry(name: &str, is_folder: bool) -> SpaceEntry {
    SpaceEntry {
        name: name.into(),
        is_folder,
        bytes: 412,
        changed_ms: now_ms(),
    }
}

fn file(bytes: &[u8]) -> SpaceFiles {
    SpaceFiles::File {
        bytes: meh_link::pairing::Bytes(bytes.to_vec()),
        content_hash: "a".into(),
        mime: String::new(),
    }
}

#[test]
fn an_empty_space_has_files_you_can_look_through_but_not_change() {
    let mut its = visit();
    let list = its.overview("Research");
    assert_eq!(names(&list["panels"]), ["Files"]);
    assert_eq!(names(&list["space"]["documents"]), ["Brief", "Memory"]);
    its.files_are(|path| match path {
        "" => Ok(SpaceFiles::Folder {
            entries: vec![
                entry("a.md", false),
                entry("notes.txt", false),
                entry("pictures", true),
            ],
        }),
        "pictures" => Ok(SpaceFiles::Folder {
            entries: vec![entry("bed.png", false)],
        }),
        "pictures/bed.png" => Ok(file(PICTURE)),
        "a.md" => Ok(file(b"# Beds\n\n- King size\n")),
        "notes.txt" => Ok(file(b"plain text")),
        "empty" => Ok(SpaceFiles::Folder { entries: vec![] }),
        "blob" => Ok(file(b"\0\0\0")),
        "log" => Ok(file(&vec![b'a'; LARGEST_WORDS as usize + 1])),
        _ => Err(ClientError::Refused {
            code: ErrorCode::Refused,
            message: "there's no such file".into(),
        }),
    });
    let root = its.looks("Research", FILES, None);
    assert_eq!(root["title"], "Files");
    assert_eq!(root["saves"], Value::Null);
    let rows = &root["view"]["rows"];
    assert_eq!(
        (&rows[0]["title"], &rows[1]["title"], &rows[2]["title"]),
        (&json!("pictures"), &json!("a.md"), &json!("notes.txt"))
    );
    assert_eq!(rows[0]["open"], "\"pictures\"");
    assert!(
        rows[1]["detail"]
            .as_str()
            .expect("a detail")
            .starts_with("412 bytes")
    );

    let inside = its.looks("Research", FILES, Some("pictures"));
    assert_eq!(inside["view"]["rows"][0]["open"], "\"pictures/bed.png\"");
    let picture = its.looks("Research", FILES, Some("pictures/bed.png"));
    assert_eq!(
        (&picture["title"], &picture["subtitle"]),
        (&json!("bed.png"), &json!("pictures/bed.png"))
    );
    assert_eq!(picture["view"]["view"], "picture");
    let research = its.space("Research");
    let panel = &its.bench.actor.panel;
    let bytes = panel.picture_in_space(research, "pictures/bed.png");
    assert_eq!(bytes.as_deref(), Some(PICTURE));
    assert_eq!(panel.picture_in_space(research, "a.md"), None);

    let markdown = its.looks("Research", FILES, Some("a.md"));
    assert_eq!(
        (&markdown["view"]["view"], &markdown["saves"]),
        (&json!("markdown"), &Value::Null)
    );
    assert_eq!(markdown["view"]["blocks"][0]["kind"], "heading");
    assert_eq!(markdown["view"]["blocks"][0]["runs"][0]["text"], "Beds");
    assert_eq!(markdown["view"]["blocks"][1]["kind"], "list");

    let plain = its.looks("Research", FILES, Some("notes.txt"));
    assert_eq!(
        (&plain["view"]["view"], &plain["saves"]),
        (&json!("code"), &Value::Null)
    );
    for (path, title) in [
        ("empty", "Nothing is in it yet"),
        ("blob", "It can't be shown here"),
        ("log", "It can't be shown here"),
    ] {
        let said = its.looks("Research", FILES, Some(path));
        assert!(said["view"].to_string().contains(title), "{path}: {said}");
    }
    let gone = its.looks("Research", FILES, Some("gone"));
    assert_eq!(gone["trouble"], "There's no such file.");
}

#[test]
fn files_on_a_device_thats_offline_name_that_device() {
    let mut its = visit();
    let pantry = its.space("Pantry");
    let owner = its.index.threads[&pantry].worker;
    let device = its.index.state.device_name(owner);
    let away = its.looks("Pantry", FILES, None);
    let why = format!("{device} is offline. Its files show once it's back.");
    assert_eq!(away["trouble"], meh_client::formatting::sentence(&why));

    its.heard.clear();
    its.bench
        .actor
        .told(Told::Offline("The gateway is offline.".to_owned()));
    its.draws();
    let cut_off = its
        .heard
        .iter()
        .find(|said| said["heard"] == "look" && said["panel"] == FILES)
        .expect("updated panel trouble once gateway is offline");
    assert_ne!(
        cut_off["trouble"],
        meh_client::formatting::sentence(&why),
        "{cut_off}"
    );
    let _ = pantry;
}

#[test]
fn a_space_overview_follows_live_screens_only_once_the_thread_exists() {
    let mut its = visit();
    let research = its.opens("Research");
    its.ask(json!({"ask": "list", "thread": research}));
    assert_eq!(its.bench.actor.screens.of(), None);

    let home = its.opens("Home");
    its.ask(json!({"ask": "list", "thread": home}));
    assert_eq!(its.bench.actor.screens.of(), Some(home));
}

#[test]
fn the_details_say_what_its_linked_to_and_where_to_manage_it() {
    let mut its = visit();
    let list = its.overview("Launch");
    let projects = list["space"]["projects"].as_array().expect("projects");
    assert_eq!(names(&list["space"]["projects"]), ["acme-api", "acme-web"]);
    assert_eq!(projects[0]["project_icon"]["kind"], "monogram");
    assert!(!projects[0]["id"].as_str().unwrap().is_empty());
    let launch_profile = its
        .index
        .state
        .profiles
        .get(&its.index.threads[&its.space("Launch")].summary.profile)
        .expect("profile")
        .name
        .clone();
    let facts = json!([
        {"name": "Computer", "says": "studio"},
        {"name": "Profile", "says": launch_profile},
    ]);
    assert_eq!(list["space"]["facts"], facts);
    assert_eq!(list["space"]["note"], "Manage this Space on your computer.");
    assert_eq!(names(&list["space"]["documents"]), ["Brief", "Memory"]);
    assert_eq!(names(&list["panels"])[..1], ["Files"]);
    assert!(!list["subthreads"].is_null());

    let home = its.overview("Home");
    assert_eq!(home["space"]["projects"], json!([]));
    assert_eq!(names(&home["space"]["facts"]), ["Computer", "Profile"]);

    let pantry = its.overview("Pantry");
    let pantry_owner = its
        .index
        .state
        .device_name(its.index.threads[&its.space("Pantry")].worker);
    assert_eq!(
        pantry["space"]["facts"][0],
        json!({"name": "Computer", "says": format!("{pantry_owner}, offline")})
    );

    let index = &its.bench.actor.board.index;
    let mut others = index.threads.iter();
    let other = others.find(|(_, its)| its.target.space().is_none());
    let (&other, _) = other.expect("a thread of a project");
    its.ask(json!({"ask": "list", "thread": other}));
    let said = its.until(|said| said["heard"] == "overview" && said["thread"] == json!(other));
    assert_eq!(said["space"], Value::Null);
}

#[test]
fn space_overview_includes_brief_and_memory_previews() {
    let mut its = visit();
    let home = its.overview_until("Home", |said| {
        let docs = &said["space"]["documents"];
        docs[0]["blocks"].is_array() && docs[1]["blocks"].is_array()
    });
    let docs = home["space"]["documents"].as_array().expect("documents");
    assert_eq!(docs.len(), 2);
    assert_eq!(
        (&docs[0]["panel"], &docs[0]["name"], &docs[0]["truncated"]),
        (&json!(BRIEF), &json!("Brief"), &json!(false))
    );
    assert_eq!(docs[0]["message"], Value::Null);
    assert!(!docs[0]["blocks"].as_array().unwrap().is_empty());
    assert_eq!(
        (&docs[1]["panel"], &docs[1]["name"], &docs[1]["truncated"]),
        (&json!(MEMORY), &json!("Memory"), &json!(false))
    );
    assert_eq!(docs[1]["blocks"][0]["kind"], "heading");
    assert_eq!(docs[1]["blocks"][0]["runs"][0]["text"], "House");

    let old = its.overview_until("Old laptop", |said| {
        let docs = &said["space"]["documents"];
        docs[0]["blocks"].is_array() && docs[1]["blocks"].is_array()
    });
    let old_docs = old["space"]["documents"].as_array().expect("documents");
    assert_eq!(
        old_docs[0]["blocks"][0]["runs"][0]["text"],
        "What's still on the old laptop."
    );
    assert!(old_docs[1]["blocks"].to_string().contains("backup drive"));

    let pantry = its.overview_until("Pantry", |said| {
        let docs = &said["space"]["documents"];
        docs[0]["message"] == "No brief yet." && docs[1]["message"].is_string()
    });
    let pantry_docs = pantry["space"]["documents"].as_array().expect("documents");
    assert_eq!(pantry_docs[0]["blocks"], Value::Null);
    assert_eq!(pantry_docs[0]["message"], "No brief yet.");
    assert_eq!(pantry_docs[1]["blocks"], Value::Null);
    let why = pantry_docs[1]["message"].as_str().expect("offline note");
    assert!(why.contains("offline") || why.contains("away"), "{why}");

    let research = its.overview_until("Research", |said| {
        said["space"]["documents"][0]["message"] == "No brief yet."
    });
    assert_eq!(names(&research["space"]["projects"]), ["acme-web"]);
    assert_eq!(names(&research["space"]["facts"]), ["Computer"]);
}

#[test]
fn a_space_is_archived_and_restored_like_a_thread() {
    let mut its = visit();
    let home = its.opens("Home");
    let does = |what: &str| json!({"ask": "tell", "thread": home, "command": {"do": what}});
    let titles = |its: &mut Visit| {
        let view = its.view();
        let rows = view["sections"][0]["rows"].as_array().expect("rows").iter();
        let titles = rows.map(|row| row["title"].as_str().expect("a title").to_owned());
        titles.collect::<Vec<_>>()
    };
    its.heard.clear();
    its.ask(does("archive"));
    assert!(its.heard.iter().any(|said| said["heard"] == "left"));
    assert!(!titles(&mut its).contains(&"Home".to_owned()));
    let info = its.view()["threads"][home.to_string()].clone();
    assert_eq!(info["archived"], true);
    assert_eq!(info["space"]["has_begun"], true);
    its.ask(does("restore"));
    assert_eq!(titles(&mut its)[0], "Home");
}

fn told(thread: &Value, command: Value) -> Value {
    json!({"ask": "tell", "thread": thread, "command": command})
}

fn dropped(thread: &Value, group: &str, before: Option<&Value>) -> Value {
    let command = json!({"do": "drop", "group": group, "before": before});
    told(thread, command)
}

#[test]
fn a_row_moves_by_one_unless_the_gateway_is_older() {
    let mut its = visit();
    assert_eq!(its.view()["can_reorder_threads"], true);
    let up = json!({"do": "move_up", "name": "Move up"});
    let down = json!({"do": "move_down", "name": "Move down"});
    let spaces = its.rows("spaces");
    let [first, second, .., last] = &spaces[..] else {
        panic!("too few Spaces: {spaces:?}");
    };
    assert_eq!(first["moves"], json!([down]));
    assert_eq!(second["moves"], json!([up, down]));
    assert_eq!(last["moves"], json!([up]));
    assert_eq!(its.rows("recent")[0]["moves"], json!([]));

    let before = its.threads("spaces");
    let (first, second) = (&first["thread"], &second["thread"]);
    its.ask(told(first, json!({"do": "move_down"})));
    assert_eq!(
        its.threads("spaces")[..2],
        [second, first].map(Value::clone)
    );
    its.ask(told(first, json!({"do": "move_up"})));
    assert_eq!(its.threads("spaces"), before);

    its.index.thread_order = None;
    its.told(its.index.clone());
    assert_eq!(its.view()["can_reorder_threads"], false);
    let spaces = its.rows("spaces");
    assert!(spaces.iter().all(|row| row["moves"] == json!([])));
}

#[test]
fn a_phone_that_may_only_read_is_offered_no_reordering() {
    let mut its = visit();
    assert_eq!(its.view()["can_reorder_threads"], true);
    let own = its.bench.actor.own().expect("own device");
    let mut index = (*its.bench.actor.board.index).clone();
    let phone = index.state.devices.get_mut(&own).expect("the phone");
    phone.kind = meh_link::pairing::DeviceKind::Phone;
    phone.may = Some(["read".to_owned()].into());
    its.told(index);
    assert_eq!(its.view()["can_reorder_threads"], false);
    let spaces = its.rows("spaces");
    assert!(spaces.iter().all(|row| row["moves"] == json!([])));
}

#[test]
fn a_row_says_where_it_can_be_dropped_and_is_dropped_there() {
    let mut its = visit();
    let older = its.threads("recent").remove(0);
    let older: ThreadId = serde_json::from_value(older).expect("an id");
    let listed = its.index.threads.get_mut(&older).expect("a thread");
    (listed.status, listed.read_at_ms) = Default::default();
    listed.summary.last_active_ms = 1;
    its.told(its.index.clone());
    let targets = |its: &mut Visit, group: &str, thread: &Value| {
        let mut rows = its.rows(group).into_iter();
        let row = rows.find(|row| row["thread"] == *thread);
        row.expect("a row")["drop_targets"].clone()
    };
    let places = |group: &str, unchanged: Value| json!({"group": group, "has_places": true, "unchanged": unchanged});
    let whole = |group: &str| json!({"group": group, "has_places": false, "unchanged": []});

    let spaces = its.threads("spaces");
    let [first, second, third, .., last] = &spaces[..] else {
        panic!("too few Spaces: {spaces:?}");
    };
    let own = places("spaces", json!([first, second]));
    assert_eq!(targets(&mut its, "spaces", first), json!([own]));
    let own = places("spaces", json!([last, null]));
    assert_eq!(targets(&mut its, "spaces", last), json!([own]));
    its.ask(dropped(first, "spaces", Some(third)));
    assert_eq!(
        its.threads("spaces")[..3],
        [second, first, third].map(Value::clone)
    );
    its.ask(dropped(first, "spaces", None));
    let spaces = its.threads("spaces");
    assert_eq!(spaces.last(), Some(first));
    for group in ["pinned", "recent", "other", "from_a_newer_app"] {
        its.ask(dropped(first, group, None));
    }
    assert_eq!(its.threads("spaces"), spaces);

    for group in ["recent", "other"] {
        let pinned = its.threads("pinned");
        let thread = its.threads("recent").remove(0);
        let on_pinned = places("pinned", json!([]));
        assert_eq!(targets(&mut its, "recent", &thread), json!([on_pinned]));
        its.ask(dropped(&thread, "pinned", None));
        assert_eq!(its.threads("pinned").last(), Some(&thread));
        let own = places("pinned", json!([thread, null]));
        let all = json!([own, whole("recent"), whole("other")]);
        assert_eq!(targets(&mut its, "pinned", &thread), all);
        its.ask(dropped(&thread, group, None));
        assert_eq!(its.threads("pinned"), pinned, "{group} unpins it");
    }
}

#[test]
fn moving_a_row_by_one_never_pins_what_was_unpinned_meanwhile() {
    let mut its = visit();
    let recent = its.threads("recent");
    let [one, two] = &recent[..2] else {
        panic!("too few threads: {recent:?}");
    };
    for thread in [one, two] {
        its.ask(told(thread, json!({"do": "pin", "pinned": true})));
    }
    let pinned = its.rows("pinned");
    let before = its.threads("pinned");
    let [.., above, below] = &pinned[..] else {
        panic!("too few pinned threads: {pinned:?}");
    };
    its.ask(told(&above["thread"], json!({"do": "move_down"})));
    assert_ne!(its.threads("pinned"), before);
    its.ask(told(&above["thread"], json!({"do": "move_up"})));
    assert_eq!(its.threads("pinned"), before);

    its.ask(told(
        &below["thread"],
        json!({"do": "pin", "pinned": false}),
    ));
    let left = its.threads("pinned");
    assert!(!left.contains(&below["thread"]));
    for action in ["move_up", "move_down"] {
        its.ask(told(&below["thread"], json!({"do": action})));
        assert_eq!(its.threads("pinned"), left, "{action} pinned it again");
    }
}

impl Visit {
    fn last_space_form(&self) -> Value {
        self.heard
            .iter()
            .rev()
            .find(|said| said["heard"] == "space_form")
            .expect("a space_form event")["form"]
            .clone()
    }

    fn first_promotable_thread(&self) -> (ThreadId, ProjectId, String) {
        let (&id, listed) = self
            .bench
            .actor
            .board
            .index
            .threads
            .iter()
            .find(|(_, l)| {
                l.summary.archived.is_none()
                    && !l.summary.has_expired()
                    && l.summary.parent.is_none()
                    && l.target.project().is_some()
            })
            .expect("an open top-level project thread");
        (
            id,
            listed.target.project().unwrap(),
            listed.summary.title.clone(),
        )
    }
}

#[test]
fn view_exposes_can_create_space_can_promote_and_new_space_in_jump() {
    let mut its = visit();
    let view = its.view();
    assert_eq!(view["can_create_space"], true);

    let (promotable, _, _) = its.first_promotable_thread();
    let home = its.space("Home");
    let subthread = *its
        .index
        .threads
        .iter()
        .find(|(_, l)| l.summary.parent.is_some())
        .expect("a subthread")
        .0;
    assert_eq!(view["threads"][promotable.to_string()]["can_promote"], true);
    assert_eq!(view["threads"][home.to_string()]["can_promote"], false);
    assert_eq!(view["threads"][subthread.to_string()]["can_promote"], false);

    let jump = its.found("new space");
    let new_space = jump
        .iter()
        .find(|row| row["place"]["new_space"] == true)
        .expect("New space in Jump to anything");
    assert_eq!(new_space["title"], "New space");
    assert_eq!(new_space["icon"], "layers");

    let mut index = (*its.bench.actor.board.index).clone();
    for worker in index.workers.values_mut() {
        worker.spaces.is_supported = false;
    }
    its.told(index);
    let view = its.view();
    assert_eq!(view["can_create_space"], false);
    assert_eq!(
        view["threads"][promotable.to_string()]["can_promote"],
        false
    );
    assert!(
        its.found("new space")
            .iter()
            .all(|row| row["place"]["new_space"] != true)
    );
}

#[test]
fn create_space_form_live_updates_and_submits() {
    let mut its = visit();
    its.heard.clear();
    its.ask(json!({"ask": "open_space_form"}));
    let form = its.last_space_form();
    assert_eq!(form["mode"], "create");
    assert_eq!(form["title"], "New space");
    assert_eq!(form["show_brief"], true);
    assert_eq!(form["promote_note"], Value::Null);
    assert_eq!(form["can_submit"], false);
    assert_eq!(form["error"], Value::Null);
    assert!(!form["runs_directly_on"].as_str().unwrap().is_empty());

    let projects = form["linked_projects"].as_array().unwrap().clone();
    assert!(!projects.is_empty());
    assert_eq!(projects[0]["project_icon"]["kind"], "monogram");
    let first_project = projects[0]["id"].as_str().unwrap().to_owned();

    its.ask(json!({
        "ask": "update_space_form",
        "name": "Garden",
        "brief": "Water the beds.",
        "toggle_project": first_project,
    }));
    let form = its.last_space_form();
    assert_eq!(form["name"], "Garden");
    assert_eq!(form["brief"], "Water the beds.");
    assert_eq!(form["can_submit"], true);
    assert!(
        form["linked_projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == first_project && p["selected"] == true)
    );

    its.ask(json!({
        "ask": "update_space_form",
        "name": "a".repeat(85),
    }));
    let invalid = its.last_space_form();
    assert_eq!(invalid["can_submit"], false);
    assert!(!invalid["error"].is_null());

    its.ask(json!({"ask": "update_space_form", "name": "Garden"}));
    let ready = its.last_space_form();
    assert_eq!(ready["can_submit"], true);
    assert_eq!(ready["error"], Value::Null);

    its.heard.clear();
    its.ask(json!({"ask": "create_space"}));
    let mut events = vec![];
    let went = loop {
        events.append(&mut its.heard);
        if let Some(go) = events.iter().find(|said| said["heard"] == "go") {
            break go.clone();
        }
        events.push(its.until(|_| true));
    };
    let thread_id: ThreadId = serde_json::from_value(went["thread"].clone()).unwrap();
    assert!(
        events
            .iter()
            .any(|said| said["heard"] == "space_form" && said["form"].is_null()),
        "form closes on success"
    );
    if !its
        .bench
        .actor
        .board
        .index
        .spaces
        .values()
        .any(|space| space.thread_id == thread_id)
    {
        its.until(|said| {
            said["heard"] == "view" && !said["threads"][thread_id.to_string()].is_null()
        });
    }
    let created = its
        .bench
        .actor
        .board
        .index
        .spaces
        .values()
        .find(|space| space.thread_id == thread_id)
        .expect("new space in index");
    assert_eq!(created.name, "Garden");
    assert!(!created.has_begun);
    assert!(
        its.bench
            .actor
            .board
            .drafts()
            .text(&meh_client::drafts::Of::Thread(thread_id))
            .is_empty(),
        "normal create does not seed a draft"
    );
}

#[test]
fn promote_to_space_prefills_seeds_editable_draft_and_never_auto_sends() {
    let mut its = visit();
    let (source_thread, project_id, source_title) = its.first_promotable_thread();
    its.heard.clear();
    its.ask(json!({"ask": "open_space_form", "promote": source_thread}));
    let form = its.last_space_form();
    assert_eq!(form["mode"], "promote");
    assert_eq!(form["title"], "Promote to Space");
    assert_eq!(form["show_brief"], false);
    assert_eq!(
        form["name"],
        meh_client::spaces::promoted_space_name(&source_title)
    );
    assert!(
        form["promote_note"]
            .as_str()
            .unwrap()
            .contains("prefills a prompt to adopt")
    );
    assert!(
        form["linked_projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == json!(project_id) && p["selected"] == true)
    );
    assert_eq!(form["can_submit"], true);

    its.ask(json!({
        "ask": "tell",
        "thread": source_thread,
        "command": {"do": "rename", "title": "Renamed live title"}
    }));
    let updated_form = its.until(|said| {
        said["heard"] == "space_form"
            && said["form"]["promote_note"]
                .as_str()
                .is_some_and(|note| note.contains("Renamed live title"))
    });
    assert!(
        updated_form["form"]["promote_note"]
            .as_str()
            .unwrap()
            .contains("Renamed live title")
    );

    its.heard.clear();
    its.ask(json!({"ask": "create_space"}));
    let went = its.until(|said| said["heard"] == "go");
    let new_thread: ThreadId = serde_json::from_value(went["thread"].clone()).unwrap();
    let expected_draft =
        meh_client::spaces::promote_draft(source_thread, "Renamed live title", true);

    assert_eq!(
        its.bench
            .actor
            .board
            .drafts()
            .text(&meh_client::drafts::Of::Thread(new_thread)),
        expected_draft
    );
    if !its
        .bench
        .actor
        .board
        .index
        .spaces
        .values()
        .any(|s| s.thread_id == new_thread)
    {
        its.until(|said| {
            said["heard"] == "view" && !said["threads"][new_thread.to_string()].is_null()
        });
    }
    let space = its
        .bench
        .actor
        .board
        .index
        .spaces
        .values()
        .find(|s| s.thread_id == new_thread)
        .expect("promoted space");
    assert!(!space.has_begun, "must never auto-send");

    let mut its2 = visit();
    let (src2, _, title2) = its2.first_promotable_thread();
    its2.ask(json!({"ask": "open_space_form", "promote": src2}));
    its2.heard.clear();
    its2.ask(json!({"ask": "create_space"}));
    let mut events = vec![];
    loop {
        events.append(&mut its2.heard);
        if events.iter().any(|e| e["heard"] == "go") {
            break;
        }
        let next = its2.until(|_| true);
        events.push(next);
    }
    let close_pos = events
        .iter()
        .position(|e| e["heard"] == "space_form" && e["form"].is_null())
        .expect("space_form closed");
    let draft_pos = events
        .iter()
        .position(|e| e["heard"] == "replace_draft" && e["focus"] == true)
        .expect("replace_draft with focus: true");
    let go_pos = events
        .iter()
        .position(|e| e["heard"] == "go")
        .expect("go event");
    assert!(close_pos < draft_pos);
    assert!(draft_pos < go_pos);
    let draft_text = events[draft_pos]["text"].as_str().unwrap();
    assert_eq!(
        draft_text,
        meh_client::spaces::promote_draft(src2, &title2, true)
    );
}

#[test]
fn promote_to_space_deep_subthreads_falls_back_to_read_only_prompt() {
    let mut its = visit();
    let initial = its.bench._runtime.block_on(meh_testing::soon(
        its.bench.actor.news.as_mut().unwrap().news.recv(),
    ));
    if let Some(told) = initial {
        its.bench.actor.told(told);
        its.draws();
    }
    let (root, project_id, title) = its.first_promotable_thread();
    let worker = its.bench.actor.board.index.threads[&root].worker;
    let profile = its.bench.actor.board.index.threads[&root].summary.profile;
    let child = ThreadId::made_at(99_001);
    let grandchild = ThreadId::made_at(99_002);

    let mut index = (*its.bench.actor.board.index).clone();
    let mut child_summary = meh_testing::thread_summary("Child", profile, 1);
    child_summary.parent = Some(root);
    let mut grandchild_summary = meh_testing::thread_summary("Grandchild", profile, 1);
    grandchild_summary.parent = Some(child);
    index.threads.insert(
        child,
        meh_link::api::Listed::new(worker, project_id, child_summary),
    );
    index.threads.insert(
        grandchild,
        meh_link::api::Listed::new(worker, project_id, grandchild_summary),
    );
    its.told(index);

    its.heard.clear();
    its.ask(json!({"ask": "open_space_form", "promote": root}));
    let form = its.last_space_form();
    assert!(
        form["promote_note"]
            .as_str()
            .unwrap()
            .contains("too deep to adopt directly")
    );

    its.heard.clear();
    its.ask(json!({"ask": "create_space"}));
    let went = its.until(|said| said["heard"] == "go");
    let new_thread: ThreadId = serde_json::from_value(went["thread"].clone()).unwrap();
    let draft = its
        .bench
        .actor
        .board
        .drafts()
        .text(&meh_client::drafts::Of::Thread(new_thread));
    assert_eq!(
        draft,
        meh_client::spaces::promote_draft(root, &title, false)
    );
    assert!(!draft.contains("thread_adopt"));
    assert!(draft.contains("thread_read"));
}

#[test]
fn promote_to_space_group_mismatch_skips_draft_seeding() {
    let mut its = visit();
    let (source_thread, _, _) = its.first_promotable_thread();
    let mut index = (*its.bench.actor.board.index).clone();
    let other_project = ProjectId::made_at(88_001);
    index.state.projects.insert(
        other_project,
        meh_link::shared::Project {
            name: "side-quest".into(),
            group: Some("Personal".into()),
            ..meh_link::shared::Project::default()
        },
    );
    for device in index.state.devices.values_mut() {
        device.group = None;
    }
    its.told(index);

    its.heard.clear();
    its.ask(json!({"ask": "open_space_form", "promote": source_thread}));
    let form = its.last_space_form();
    assert_eq!(form["show_group"], true);
    assert_eq!(form["group_locked"], false);

    let target_group = if form["group"] == json!("Personal") {
        Value::Null
    } else {
        json!("Personal")
    };
    its.ask(json!({"ask": "update_space_form", "group": target_group}));
    let form = its.last_space_form();
    assert!(
        form["promote_note"]
            .as_str()
            .unwrap()
            .contains("different group")
    );
    assert!(
        form["linked_projects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["selected"] == false),
        "incompatible linked projects are cleared when group changes"
    );

    its.heard.clear();
    its.ask(json!({"ask": "create_space"}));
    let went = its.until(|said| said["heard"] == "go");
    let new_thread: ThreadId = serde_json::from_value(went["thread"].clone()).unwrap();
    assert!(
        its.bench
            .actor
            .board
            .drafts()
            .text(&meh_client::drafts::Of::Thread(new_thread))
            .is_empty(),
        "no draft seeded when space group differs from promoted thread group"
    );
}

#[test]
fn create_space_error_keeps_form_open_and_regenerates_id_when_not_arrived() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let mut its = visit();
    let created_thread = ThreadId::made_at(77_001);
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_ids = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let calls_ref = calls.clone();
    let seen_ref = seen_ids.clone();
    let says = Says::with(move |name, body| match name {
        "CreateSpace" => {
            seen_ref
                .lock()
                .unwrap()
                .push(body["id"].as_str().unwrap_or_default().to_owned());
            let attempt = calls_ref.fetch_add(1, Ordering::SeqCst);
            match attempt {
                0 => Err(ClientError::Refused {
                    code: ErrorCode::Refused,
                    message: "this device isn't allowed to do that".into(),
                }),
                _ => Ok(json!(meh_link::api::SpaceSummary {
                    thread_id: created_thread,
                    owner_device_id: serde_json::from_value(body["owner_device_id"].clone())
                        .unwrap(),
                    name: body["name"].as_str().unwrap().to_owned(),
                    group: serde_json::from_value(body["group"].clone()).unwrap(),
                    icon: None,
                    linked_projects: serde_json::from_value(body["linked_projects"].clone())
                        .unwrap(),
                    inputs_rev: 1,
                    has_begun: false,
                    unavailable: false,
                    deleting: false,
                    memory_hash: None,
                    files_rev: 0,
                })),
            }
        }
        _ => Ok(Value::Null),
    });
    let runtime = its.bench.actor.runtime.clone();
    let within = runtime.enter();
    its.bench.actor.news = None;
    let stub_link = says.link();
    let stub_device = stub_link.paired().device;
    its.bench.actor.board.connects(stub_link);
    drop(within);
    let mut stub_index = its.index.clone();
    stub_index.state.devices.insert(
        stub_device,
        meh_link::shared::Device::new(
            "iPhone".into(),
            meh_link::pairing::DeviceKind::Phone,
            meh_link::keys::DeviceKey::generate().public(),
        ),
    );
    its.told(stub_index);

    its.ask(json!({"ask": "open_space_form"}));
    its.ask(json!({"ask": "update_space_form", "name": "Workshop"}));
    let first_id = its
        .bench
        .actor
        .space_form
        .current_space_id()
        .expect("space id");

    its.heard.clear();
    its.ask(json!({"ask": "create_space"}));
    let errored = its.until(|said| {
        said["heard"] == "space_form"
            && !said["form"].is_null()
            && said["form"]["submitting"] == false
            && !said["form"]["error"].is_null()
    });
    assert!(
        errored["form"]["error"]
            .as_str()
            .unwrap()
            .contains("isn't allowed")
    );
    assert_eq!(errored["form"]["can_submit"], true);
    let second_id = its
        .bench
        .actor
        .space_form
        .current_space_id()
        .expect("regenerated space id");
    assert_ne!(
        first_id, second_id,
        "SpaceId must regenerate when !may_have_arrived"
    );

    its.heard.clear();
    its.ask(json!({"ask": "create_space"}));
    let mut events = vec![];
    let went = loop {
        events.append(&mut its.heard);
        if let Some(go) = events.iter().find(|said| said["heard"] == "go") {
            break go.clone();
        }
        events.push(its.until(|_| true));
    };
    assert_eq!(went["thread"], json!(created_thread));
    assert!(
        events
            .iter()
            .any(|said| said["heard"] == "space_form" && said["form"].is_null())
    );
    let recorded = seen_ids.lock().unwrap();
    assert_eq!(recorded.len(), 2);
    assert_ne!(recorded[0], recorded[1]);
}

#[test]
fn space_form_commands_are_refused_while_locked() {
    let mut its = visit();
    its.ask(json!({"ask": "choose_lock", "on": true}));
    its.ask(json!({"ask": "lock"}));
    for ask in [
        json!({"id": 1, "ask": "open_space_form"}),
        json!({"id": 2, "ask": "update_space_form", "name": "Home"}),
        json!({"id": 3, "ask": "close_space_form"}),
        json!({"id": 4, "ask": "create_space"}),
    ] {
        its.heard.clear();
        its.ask(ask);
        let reply = its
            .heard
            .iter()
            .find(|said| said["heard"] == "reply")
            .expect("refusal reply");
        assert_eq!(reply["error"], "meh is locked");
    }
}

#[test]
fn space_form_closes_on_suspend_and_reflects_operate_scope_and_device_group_changes() {
    let mut its = visit();
    its.ask(json!({"ask": "open_space_form"}));
    its.ask(json!({"ask": "update_space_form", "name": "Studio"}));
    let picked_device: DeviceId =
        serde_json::from_value(its.last_space_form()["device"].clone()).unwrap();

    let mut index = (*its.bench.actor.board.index).clone();
    index.state.devices.get_mut(&picked_device).unwrap().group = Some("Lab".into());
    its.told(index);
    let form = its.last_space_form();
    assert_eq!(form["group"], "Lab");
    assert_eq!(form["group_locked"], true);

    let own = its.bench.actor.own().unwrap();
    let mut restricted = (*its.bench.actor.board.index).clone();
    let device = restricted.state.devices.get_mut(&own).unwrap();
    device.kind = meh_link::pairing::DeviceKind::Phone;
    device.may = Some(["read".to_owned()].into());
    its.told(restricted);
    let form = its.last_space_form();
    assert_eq!(form["can_submit"], false);
    assert!(
        form["error"]
            .as_str()
            .unwrap()
            .contains("isn't allowed for this device")
    );
    assert!(
        its.found("new space")
            .iter()
            .all(|row| row["place"]["new_space"] != true)
    );

    its.heard.clear();
    its.bench.actor.told(Told::Suspended);
    its.draws();
    assert_eq!(its.last_space_form(), Value::Null);
}
