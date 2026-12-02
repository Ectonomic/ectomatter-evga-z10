//! The Z10's core, started as Ectomatter starts it (`ectomatter-host`) on a
//! fake keyboard, and held to what EVGA's own editor sent, what the core
//! hears of the keys, what it puts on the keyboard's screen and how it keeps
//! the lighting preview's beat; and to what it says the keyboard is.
//!
//! This is the core's own test, in the core's repository: Ectomatter's tests
//! know no core. It runs the core's module as built (../core.wasm, by
//! tools/build-cores.sh inside Ectomatter's repository, which links this one).

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ectomatter_host::{Core, DeviceInfo, Hid, Manifest, Usb};
use serde_json::Value;

/// This core's folder: the checks' own, one up.
fn core_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    assert!(dir.join("core.wasm").exists(), "the Z10's module isn't built: run tools/build-cores.sh");
    dir
}

/// Meet the core as the protocol starts (`ectomatter_host::initialize`), in a
/// fixed locale so the words it gives are the same on every computer.
fn initialize(core: &Core, more: Value) -> Result<Value, String> {
    ectomatter_host::initialize(core, more, "en-US")
}

/// The Z10's collection, as a fake computer lists it.
fn z10() -> DeviceInfo {
    DeviceInfo { vendor: 0x3842, product: 0x2611, interface: 1, usage_page: 0x0008, usage: 0x004B, path: "fake".into() }
}

/// A computer with one fake Z10 and a device of another maker (made up) that
/// the core must leave alone: the one opened is `hid`.
struct One(Option<Box<dyn Hid>>);

impl Usb for One {
    fn devices(&mut self) -> Vec<DeviceInfo> {
        vec![z10(), DeviceInfo { vendor: 0x1234, product: 0x5678, interface: 0, usage_page: 0xFFC0, usage: 1, path: "other".into() }]
    }
    fn open(&mut self, _: &DeviceInfo) -> Result<Box<dyn Hid>, String> {
        self.0.take().ok_or_else(|| "opened twice".to_string())
    }
}

/// Report 10 as the old screen service built it: `0a ea 02 <cmd> 00 00 00 <checksum>`
/// and eighty Windows-1252 characters, four rows of twenty, each as the
/// keyboard's table has it (the full block 0xDB, which lights the whole cell).
/// `cmd` 1 draws them; 0 hands the screen back to the keyboard's own screens.
/// (Kept as that service's own, which the Z10's core is checked against: the
/// core builds the frames sent now.)
fn frame(rows: &[String], cmd: u8) -> [u8; 88] {
    let mut text = Vec::with_capacity(80);
    for i in 0..4 {
        let r: Vec<char> = rows.get(i).map_or("", |s| s.as_str()).chars().take(20).collect();
        for k in 0..20 {
            text.push(evga_z10::lcd::cp1252(r.get(k).copied().unwrap_or(' ')));
        }
    }
    let mut buf = [0u8; 88];
    buf[0..4].copy_from_slice(&[0x0a, 0xea, 0x02, cmd]);
    buf[7] = 0u8.wrapping_sub(text.iter().fold(0u8, |a, b| a.wrapping_add(*b)));
    buf[8..88].copy_from_slice(&text);
    buf
}

#[test]
fn frames_as_the_service_built_them() {
    let f = frame(&["CPU 64\u{b0} 5%".into(), "AB".into()], 1);
    assert_eq!(&f[0..4], &[0x0a, 0xea, 0x02, 0x01]);
    assert_eq!(f[8 + 6], 0xB0);
    assert_eq!(f[8..88].iter().fold(0u8, |a, b| a.wrapping_add(*b)).wrapping_add(f[7]), 0);
    assert_eq!(frame(&[], 0)[3], 0);
    // the full block Fire and Spectrum draw with: the code the keyboard lights a whole cell for
    assert_eq!(frame(&["\u{2588}\u{2580}".into()], 1)[8..10], [0xDB, b'?']);
}

/// A core opens only what its manifest matches: the Z10's never sees another maker's device.
#[test]
fn a_core_sees_only_the_devices_its_manifest_names() {
    let m = Manifest::read(&core_dir()).unwrap();
    let mut run_ok = 0;
    for d in One(None).devices() {
        if m.matches.iter().any(|x| x.takes(&d)) {
            run_ok += 1;
            assert_eq!(d.vendor, 0x3842);
        }
    }
    assert_eq!(run_ok, 1);
}

/// What the core says the keyboard is, started alone (`described_alone`) with
/// no keyboard plugged in: the facts the app once held for itself in its own
/// tests, which are the core's to keep. The sliders: two, the dimmer (its own
/// job the backlight) and the volume slider (its own job the volume), each
/// of which the app can give the backlight, the volume or the microphone
/// besides: the backlight because the description has a setting whose role
/// is the backlight; the volume and microphone are the app's own to offer.
/// The effects, in order, and Plays: EVGA's start and stop, as LedStartMode
/// and LedStopMode name them, together.
fn described() -> Value {
    let d = ectomatter_host::described_alone(&core_dir(), "en-US", Duration::from_secs(60));
    assert!(!d.is_null(), "the core described nothing");
    d
}

#[test]
fn the_z10_core_describes_its_sliders() {
    let d = described();
    let sliders = d["capabilities"]["input"]["sliders"].as_array().expect("sliders");
    let of = |s: &Value| (s["id"].as_str().unwrap().to_string(), s["called"].as_str().unwrap().to_string(), s["own"].as_str().unwrap().to_string());
    assert_eq!(sliders.iter().map(of).collect::<Vec<_>>(), [("dimmer".into(), "dimmer".into(), "backlight".into()), ("volume".into(), "volume slider".into(), "output".into())]);
    assert_eq!(sliders[0]["label"], "Dimmer");
    assert_eq!(sliders[1]["label"], "Volume");
    // (the backlight is a setting, which is what lets either slider be given that job)
    let items = d["capabilities"]["settings"]["items"].as_array().unwrap();
    assert!(items.iter().any(|s| s["role"] == "backlight"), "a setting whose role is the backlight");
}

#[test]
fn the_z10_core_describes_its_effects_and_when_they_play() {
    let d = described();
    let effects = d["capabilities"]["lighting"]["effects"].as_array().unwrap();
    let ids: Vec<&str> = effects.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["off", "static", "breathing", "pulse", "spiral", "wave", "stars", "trigger", "custom"]);
    // (Per key is painted by hand; Off has nothing to set; the rest each lay their settings out)
    assert_eq!(effects[8]["paint"], true);
    assert!(effects[0].get("params").is_none());
    for e in &effects[1..8] {
        let id = e["id"].as_str().unwrap();
        let layout = d["layout"]["lighting"][id].as_array().unwrap_or_else(|| panic!("{id} has a layout"));
        for item in layout.iter().flat_map(|g| g["show"].as_array().unwrap()) {
            let shown = item.as_str().unwrap();
            assert!(e["params"].get(shown).is_some(), "{id} shows {shown}, which it doesn't describe");
        }
    }
    // Plays is the keyboard's start and stop together, both ways: the six pairs EVGA's LedStartMode and
    // LedStopMode make, with a rule between those that start with the profile and those that start on a press
    let plays = &effects[4]["params"]["plays"];
    assert_eq!(plays["fields"], serde_json::json!(["/start", "/stop"]));
    assert_eq!(plays["default"], serde_json::json!([0, 0]));
    let options: Vec<(Value, &str, bool)> = plays["options"].as_array().unwrap().iter().map(|o| (o["value"].clone(), o["label"].as_str().unwrap(), o["rule"] == true)).collect();
    let pairs: Vec<Value> = options.iter().map(|o| o.0.clone()).collect();
    assert_eq!(pairs, [serde_json::json!([0, 0]), serde_json::json!([0, 1]), serde_json::json!([0, 2]), serde_json::json!([1, 0]), serde_json::json!([1, 2]), serde_json::json!([1, 1])]);
    assert_eq!(options.iter().filter(|o| o.2).count(), 1);
    assert!(options[3].2, "the rule is before the first that starts on a press");
    assert_eq!(options[0].1, "All the time");
    assert_eq!(plays["other"], "Something else (start {0}, stop {1})");
}

/// How the keys look (`lighting/look`), asked of the module as built: it answers
/// for the light its description says it can (`look`), and for no other; an
/// effect it describes as moving gives frames that differ and says it moves; a
/// Pulse jumps from color to color with nothing between, as the keyboard's
/// firmware draws it; a press (Reactive) lights its key and fades; Stars twinkle
/// and are taken back when asked for again from an earlier moment. The effects
/// asked about are the description's own.
#[test]
fn the_z10_core_says_how_its_keys_look() {
    let d = described();
    let data = std::env::temp_dir().join(format!("ectomatter-core-look-{}", std::process::id()));
    let core = Core::start(&core_dir(), data.clone(), Box::new(One(None))).unwrap();
    initialize(&core, Value::Null).unwrap();
    let light = &d["capabilities"]["lighting"]["lights"][0];
    assert_eq!(light["look"], true, "the keys' light says it can be looked at");
    let c = |r: u8, g: u8, b: u8| serde_json::json!({ "brightness": 255, "color": [r, g, b] });
    let look = |lighting: Value, at: &[f64], presses: Value| core.call("lighting/look", &serde_json::json!({ "light": light["id"], "lighting": lighting, "at": at, "presses": presses })).unwrap();
    // a light it has never heard of, and one it describes without a look
    assert!(core.call("lighting/look", &serde_json::json!({ "light": "knob", "lighting": {}, "at": [0] })).is_err());
    assert!(core.call("lighting/look", &serde_json::json!({ "light": "screen", "lighting": {}, "at": [0] })).is_err());
    let lit = |frame: &Value| frame["controls"].as_object().unwrap().len();
    let first = |frame: &Value| frame["controls"].as_object().unwrap().values().next().unwrap().clone();
    for e in d["capabilities"]["lighting"]["effects"].as_array().unwrap() {
        let id = e["id"].as_str().unwrap();
        if e["paint"] == true || id == "off" || e["reactive"] == true {
            continue;
        }
        // (a speed setting is how it describes that the effect moves on its own)
        let moving = e["params"].as_object().is_some_and(|p| p.values().any(|s| s["speed"] == true));
        let settings = serde_json::json!({ "colors": [c(255, 0, 0), c(0, 255, 0), c(0, 0, 255)], "cycle": 3000, "brightness": 255, "color": [9, 200, 3] });
        let a = look(serde_json::json!({ "effect": id, "effects": { id: settings } }), &[100.0, 900.0, 1700.0, 2500.0], Value::Null);
        assert_eq!(a["moves"], moving, "{id}");
        let frames = a["frames"].as_array().unwrap();
        assert_eq!(frames.len(), if moving { 4 } else { 1 }, "{id}: a look that does not move is one frame for good");
        if id != "stars" {
            assert!(lit(&frames[0]) > 100, "{id} lights the keys");
        }
        if moving && id != "stars" {
            assert_ne!(frames[0]["controls"], frames[3]["controls"], "{id} moves");
        }
    }
    // Pulse: 3 s a color, the whole color from the first moment of its step to the last
    let pulse = serde_json::json!({ "effect": "pulse", "effects": { "pulse": { "zone": 128, "cycle": 9000, "count": 3, "random": 0, "colors": [c(255, 0, 0), c(0, 255, 0), c(255, 255, 255)] } } });
    let a = look(pulse, &[0.0, 2999.0, 3000.0, 7500.0, 9000.0], Value::Null);
    let colors: Vec<Value> = a["frames"].as_array().unwrap().iter().map(first).collect();
    assert_eq!(colors, [[255.0, 0.0, 0.0, 1.0], [255.0, 0.0, 0.0, 1.0], [0.0, 255.0, 0.0, 1.0], [255.0, 255.0, 255.0, 1.0], [255.0, 0.0, 0.0, 1.0]].map(|c| serde_json::json!(c)));
    // a zone lights only its keys
    let zoned = serde_json::json!({ "effect": "static", "effects": { "static": { "zone": 0x10, "brightness": 255, "color": [1, 2, 3] } } });
    assert_eq!(lit(&look(zoned, &[0.0], Value::Null)["frames"][0]), 4);
    // Reactive: a press lights its key for as long as the effect says, and fades; nothing pressed is dark and still
    let reactive = d["capabilities"]["lighting"]["effects"].as_array().unwrap().iter().find(|e| e["reactive"] == true).unwrap()["id"].as_str().unwrap().to_string();
    let l = serde_json::json!({ "effect": reactive, "effects": { reactive.clone(): { "zone": 128, "shift": 200, "submode": 1, "colors": [c(9, 9, 9)] } } });
    let still = look(l.clone(), &[0.0, 50.0], Value::Null);
    assert_eq!((still["moves"].clone(), still["frames"].as_array().unwrap().len(), lit(&still["frames"][0])), (serde_json::json!(false), 1, 0));
    let pressed = look(l, &[1000.0, 1300.0, 1700.0], serde_json::json!([{ "control": "esc", "at": 1000.0 }]));
    let frames = pressed["frames"].as_array().unwrap();
    assert_eq!(frames.iter().map(lit).collect::<Vec<_>>(), [1, 1, 0]);
    assert_eq!(pressed["press_ms"], 600.0);
    assert_eq!(pressed["moves"], false, "the press is over by the last moment");
    assert!(frames[0]["controls"]["esc"][3].as_f64().unwrap() > frames[1]["controls"]["esc"][3].as_f64().unwrap());
    // Stars: the same moments asked for again after later ones give the same stars
    let sky = serde_json::json!({ "effect": "stars", "effects": { "stars": { "cycle": 1000, "brightness": 255 } } });
    let run: Vec<f64> = (0..60).map(|i| i as f64 * 33.0).collect();
    let once = look(sky.clone(), &run, Value::Null);
    let again = look(sky, &run[30..], Value::Null);
    assert_eq!(once["frames"].as_array().unwrap()[30..], again["frames"].as_array().unwrap()[..]);
    assert!(once["frames"].as_array().unwrap().iter().any(|f| lit(f) > 0), "some star twinkled");
    let _ = std::fs::remove_dir_all(&data);
}

/// The screen's reports as the old screen service sent them, for every set
/// of rows the app's own screen player was held to (fixtures/screen_rows.json:
/// the Stats page on four made-up computers, and every frame the service
/// sent in its loops): the core builds the same report, byte for byte.
#[test]
fn the_core_builds_the_screens_report_as_the_service_did() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/screen_rows.json");
    let all: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let all = all.as_array().unwrap();
    assert!(all.len() > 100);
    for rows in all {
        let rows: Vec<String> = rows.as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect();
        let r: Vec<&str> = rows.iter().map(String::as_str).collect();
        assert_eq!(evga_z10::lcd::lcd_frame(&r), frame(&rows, 1).to_vec(), "{rows:?}");
    }
}

/// A recorded exchange: each report sent ("set") or answer read ("get").
type Log = Arc<Mutex<VecDeque<(String, Vec<u8>)>>>;

/// A keyboard that replays a recorded exchange, as evga-z10's parity
/// test does: every report sent must be the next in the log, and every read
/// gives the next recorded answer. The first difference is kept.
struct Replay {
    log: Log,
    wrong: Arc<Mutex<Option<String>>>,
}

impl Replay {
    fn next(&mut self, kind: &str) -> Result<Vec<u8>, String> {
        let e = self.log.lock().unwrap().pop_front();
        let r = match e {
            Some((k, b)) if k == kind => Ok(b),
            Some((k, _)) => Err(format!("{kind} where the original did {k}")),
            None => Err(format!("{kind} past the end of the original")),
        };
        if let Err(e) = &r {
            self.wrong.lock().unwrap().get_or_insert(e.clone());
        }
        r
    }
}

impl Hid for Replay {
    fn send_feature(&mut self, report: &[u8]) -> Result<(), String> {
        let want = self.next("set")?;
        if want != report {
            let e = format!("sent {report:02x?}, the original sent {want:02x?}");
            self.wrong.lock().unwrap().get_or_insert(e.clone());
            return Err(e);
        }
        Ok(())
    }
    fn get_feature(&mut self, report_id: u8, len: usize) -> Result<Vec<u8>, String> {
        let answer = self.next("get")?;
        if (answer[0], answer.len()) != (report_id, len) {
            let e = format!("read report {report_id} of {len}, the original read {} of {}", answer[0], answer.len());
            self.wrong.lock().unwrap().get_or_insert(e.clone());
            return Err(e);
        }
        Ok(answer)
    }
    fn write(&mut self, _: &[u8]) -> Result<usize, String> {
        Err("the Z10 is sent only feature reports".into())
    }
    fn read(&mut self, _: u32) -> Result<Vec<u8>, String> {
        Err("the Z10 is sent only feature reports".into())
    }
}

/// The original editor's exchange less the reads it repeated: it read
/// each stored macro twice in a row (once for its settings, again for its
/// steps), and the Z10's code reads each once. Every report written stays.
fn reads_once(log: &Log) {
    let mut l = log.lock().unwrap();
    let mut out = VecDeque::new();
    let mut seen = std::collections::HashSet::new();
    while let Some((kind, b)) = l.pop_front() {
        if kind == "set" && b[0] == 9 {
            if b[3] != 1 || b[4] == 0 {
                seen.clear();
            } else if !seen.insert(b[4]) {
                l.pop_front(); // and its answer
                continue;
            }
        }
        out.push_back((kind, b));
    }
    *l = out;
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A layer of the keyboard's keys, four bytes each in order, by the keys'
/// ids as shared actions (a value that isn't four bytes kept as it is, for
/// the core to refuse).
fn shared_layer(keys: &Value) -> Value {
    let keys = keys.as_array().cloned().unwrap_or_default();
    let m: serde_json::Map<String, Value> = keys
        .iter()
        .enumerate()
        .take(evga_z10::protocol::NKEYS)
        .map(|(pos, d)| {
            let bytes: Option<Vec<u8>> = d.as_array().filter(|a| a.len() == 4).and_then(|a| a.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect());
            let v = bytes.map_or_else(|| d.clone(), |b| evga_z10::shared::action_of([b[0], b[1], b[2], b[3]]).write());
            (evga_z10::shared::control(pos).unwrap().to_string(), v)
        })
        .collect();
    Value::Object(m)
}

/// A profile the original editor read or saved, in the shared shapes.
fn shared_profile(p: &Value) -> Value {
    evga_z10::shared::profile_of_view(p)
}

/// What the original editor saved, as `profiles/set` takes it: only what it gave.
fn shared_save(n: &Value, body: &Value) -> Value {
    let mut out = serde_json::json!({ "profile": n });
    if let Some(name) = body.get("name") {
        out["name"] = name.clone();
    }
    if let Some(l) = body.get("lighting") {
        out["lighting"] = evga_z10::shared::lighting_of(l);
    }
    let mut keys = serde_json::Map::new();
    for (field, layer) in [("keys", "base"), ("fnkeys", "fn")] {
        if let Some(k) = body.get(field).filter(|k| !k.is_null()) {
            keys.insert(layer.into(), shared_layer(k));
        }
    }
    if !keys.is_empty() {
        out["keys"] = Value::Object(keys);
    }
    out
}

/// Every macro as the original editor read them, in the shared shapes.
fn shared_macros(m: &Value) -> Value {
    Value::Object(m.as_object().unwrap().iter().map(|(i, v)| (i.clone(), evga_z10::shared::macro_of(v))).collect())
}

/// The original editor's whole read of the keyboard, as `device/read` gives it.
fn shared_state(s: &Value) -> Value {
    evga_z10::shared::read_of_state(s)
}

/// Every editor action in evga-z10's parity vectors (the original
/// editor's exchanges with the keyboard), run through the Z10's module in
/// the core protocol's shared shapes: the same reports sent byte for byte,
/// and the same answers given, in those shapes.
#[test]
fn the_z10_module_sends_what_the_original_editor_sent() {
    let root = core_dir().join("parity");
    let mut files = vec![root.join("vectors.json.gz")];
    if let Ok(dir) = std::fs::read_dir(root.join("private")) {
        files.extend(dir.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".json.gz")));
    }
    let data = std::env::temp_dir().join(format!("ectomatter-core-test-{}", std::process::id()));
    let mut cases = 0;
    for f in files {
        let mut text = String::new();
        flate2::read::GzDecoder::new(std::fs::File::open(&f).unwrap()).read_to_string(&mut text).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        for c in v["device"]["editor"].as_array().unwrap() {
            let name = format!("{}: {}", f.file_name().unwrap().to_string_lossy(), c["name"].as_str().unwrap());
            let log: Log = Arc::new(Mutex::new(c["log"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_string(), unhex(e[1].as_str().unwrap()))).collect()));
            reads_once(&log);
            let wrong = Arc::new(Mutex::new(None));
            let hid = Replay { log: log.clone(), wrong: wrong.clone() };
            let core = Core::start(&core_dir(), data.clone(), Box::new(One(Some(Box::new(hid))))).unwrap();
            initialize(&core, serde_json::json!({ "backups": false })).unwrap();
            let kind = c["name"].as_str().unwrap().split(' ').next().unwrap();
            let (got, want) = match kind {
                "state" => (core.call("device/read", &Value::Null), shared_state(&c["result"])),
                "save" => (core.call("profiles/set", &shared_save(&c["n"], &c["body"])), shared_profile(&c["result"])),
                "write_macro" if c["body"].get("delete").is_some() => (core.call("macros/delete", &serde_json::json!({ "macro": c["index"] })), shared_macros(&c["result"])),
                "write_macro" => {
                    let mut body = c["body"].clone();
                    if let Some(steps) = body["steps"].as_array() {
                        body["steps"] = Value::Array(evga_z10::shared::steps_of(steps));
                    }
                    body["macro"] = c["index"].clone();
                    (core.call("macros/set", &body), shared_macros(&c["result"]))
                }
                "activate" => (core.call("profiles/activate", &serde_json::json!({ "profile": c["n"] })), c["result"].clone()),
                other => panic!("no replay for {other}"),
            };
            if c["error"] == true {
                assert!(got.is_err(), "{name}: should fail");
            } else {
                assert_eq!(*wrong.lock().unwrap(), None, "{name}");
                assert_eq!(got.unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: result");
            }
            assert!(log.lock().unwrap().is_empty(), "{name}: stopped short of the original");
            cases += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&data);
    assert!(cases > 0);
    eprintln!("{cases} editor actions replayed through the module");
}

/// A keyboard that takes every report and says it did, keeping when each
/// preview frame (report 7) came.
struct Clock(Arc<Mutex<Vec<Instant>>>, Vec<u8>);

impl Hid for Clock {
    fn send_feature(&mut self, report: &[u8]) -> Result<(), String> {
        if report[0] == 7 {
            self.0.lock().unwrap().push(Instant::now());
        }
        self.1 = report.to_vec();
        Ok(())
    }
    fn get_feature(&mut self, report_id: u8, len: usize) -> Result<Vec<u8>, String> {
        let last = &self.1;
        let mut r = vec![report_id, 0xEA, 0x02, *last.get(3).unwrap_or(&0), *last.get(4).unwrap_or(&0), 0, 0xC0];
        r.resize(len, 0);
        Ok(r)
    }
    fn write(&mut self, _: &[u8]) -> Result<usize, String> {
        Ok(0)
    }
    fn read(&mut self, _: u32) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

/// One of the fake Z10's interfaces as its key reports are read: each
/// report once, and an error once the keyboard is unplugged.
struct Ear(Arc<Mutex<VecDeque<Vec<u8>>>>, Arc<std::sync::atomic::AtomicBool>);

impl Hid for Ear {
    fn send_feature(&mut self, _: &[u8]) -> Result<(), String> {
        Err("nothing is sent where the keys are read".into())
    }
    fn get_feature(&mut self, _: u8, _: usize) -> Result<Vec<u8>, String> {
        Err("nothing is asked where the keys are read".into())
    }
    fn write(&mut self, _: &[u8]) -> Result<usize, String> {
        Err("nothing is sent where the keys are read".into())
    }
    fn read(&mut self, _: u32) -> Result<Vec<u8>, String> {
        if self.1.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("unplugged".into());
        }
        Ok(self.0.lock().unwrap().pop_front().unwrap_or_default())
    }
}

/// A computer with a fake Z10 on all three of its interfaces, as hidapi
/// lists them: one entry for each collection, an interface's collections
/// sharing its path. The editor's collection keeps every report sent to
/// it; each interface opened anew gives its key reports.
struct Z10Whole {
    editor: Option<Box<dyn Hid>>,
    reports: [Arc<Mutex<VecDeque<Vec<u8>>>>; 3],
    gone: Arc<std::sync::atomic::AtomicBool>,
}

impl Usb for Z10Whole {
    fn devices(&mut self) -> Vec<DeviceInfo> {
        if self.gone.load(std::sync::atomic::Ordering::Relaxed) {
            return Vec::new();
        }
        let d = |interface: i32, usage_page: u16, usage: u16| DeviceInfo { vendor: 0x3842, product: 0x2611, interface, usage_page, usage, path: format!("kb{interface}") };
        vec![d(0, 0x01, 0x06), d(1, 0x01, 0x02), d(1, 0x0C, 0x01), d(1, 0x08, 0x4B), d(2, 0x01, 0x06), d(2, 0x08, 0x4B)]
    }
    fn open(&mut self, d: &DeviceInfo) -> Result<Box<dyn Hid>, String> {
        if (d.interface, d.usage_page) == (1, 0x08) {
            return self.editor.take().ok_or_else(|| "the editor's collection opened twice".to_string());
        }
        if (d.interface, d.usage_page) == (2, 0x08) {
            return Err("the ten-key interface's indicators were opened for commands".into());
        }
        let i = d.interface as usize;
        Ok(Box::new(Ear(self.reports[i].clone(), self.gone.clone())))
    }
}

/// Asked to watch, the Z10's core hears the keyboard's own key reports: a
/// key on a host slot, pressed and let go, by its slot; every other key,
/// a modifier and a media key only while every press is watched, each by
/// what it sent; and, unplugged, everything held let go. Nothing is ever
/// sent to the keyboard for it.
#[test]
fn the_z10_core_hears_its_keys() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let editor = Sent(sent.clone(), Clock(Arc::new(Mutex::new(Vec::new())), Vec::new()), Arc::new(Mutex::new(Vec::new())));
    let reports: [Arc<Mutex<VecDeque<Vec<u8>>>>; 3] = Default::default();
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let usb = Z10Whole { editor: Some(Box::new(editor)), reports: reports.clone(), gone: gone.clone() };
    let data = std::env::temp_dir().join(format!("ectomatter-core-keys-{}", std::process::id()));
    let core = Core::start(&core_dir(), data.clone(), Box::new(usb)).unwrap();
    initialize(&core, serde_json::json!({ "backups": false })).unwrap();
    assert_eq!(core.call("input/watch", &serde_json::json!({ "all": false })).unwrap()["listening"], true);
    let heard = |n: usize| {
        let mut got: Vec<(String, Value)> = Vec::new();
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(10));
            got.extend(core.told().into_iter().filter(|(m, _)| m.starts_with("input/")));
            if got.len() >= n {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(60));
        got.extend(core.told().into_iter().filter(|(m, _)| m.starts_with("input/")));
        got.into_iter().map(|(m, p)| (m, p["sends"].clone())).collect::<Vec<_>>()
    };
    let push = |i: usize, r: Vec<u8>| reports[i].lock().unwrap().push_back(r);
    let ten = |keys: &[u8]| {
        let mut r = vec![0x10, 0, 0];
        r.extend(keys);
        r.resize(13, 0);
        r
    };
    let ev = |m: &str, v: Value| (m.to_string(), v);
    // a key on host slot 2 (the code 0xA7), with a letter beside it, then
    // both let go: the slot alone is told, the letter unwatched
    push(2, ten(&[0x04, 0xA7]));
    push(2, ten(&[0x04]));
    push(2, ten(&[]));
    assert_eq!(heard(2), [ev("input/down", serde_json::json!({ "host": 2 })), ev("input/up", serde_json::json!({ "host": 2 }))]);
    // every press, watched: Left Shift and A on the boot report, then a
    // media key; each in the order it came, and let go the same way
    core.call("input/watch", &serde_json::json!({ "all": true })).unwrap();
    push(0, vec![0x02, 0, 0x04, 0, 0, 0, 0, 0]);
    push(1, vec![0x02, 0xE9, 0x00]);
    assert_eq!(heard(3), [ev("input/down", serde_json::json!({ "key": "LeftShift" })), ev("input/down", serde_json::json!({ "key": "A" })), ev("input/down", serde_json::json!({ "media": "VolumeUp" }))]);
    push(0, vec![0; 8]);
    push(1, vec![0x02, 0, 0]);
    assert_eq!(heard(3), [ev("input/up", serde_json::json!({ "key": "LeftShift" })), ev("input/up", serde_json::json!({ "key": "A" })), ev("input/up", serde_json::json!({ "media": "VolumeUp" }))]);
    // a key pressed and let go between two listens is told both ways
    push(0, vec![0, 0, 0x05, 0, 0, 0, 0, 0]);
    push(0, vec![0; 8]);
    assert_eq!(heard(2), [ev("input/down", serde_json::json!({ "key": "B" })), ev("input/up", serde_json::json!({ "key": "B" }))]);
    // unplugged with a key held: it is let go
    push(2, ten(&[0x06]));
    assert_eq!(heard(1), [ev("input/down", serde_json::json!({ "key": "C" }))]);
    gone.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(heard(1), [ev("input/up", serde_json::json!({ "key": "C" }))]);
    assert!(sent.lock().unwrap().is_empty(), "nothing sent to the keyboard");
    let _ = std::fs::remove_dir_all(&data);
}

/// The display's rows go to the keyboard as the screen player sent them
/// itself (report 10, byte for byte), and handing the screen back sends
/// the player's own last frame (its fourth byte 0).
#[test]
fn the_z10_core_shows_what_the_player_sent() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let editor = Sent(sent.clone(), Clock(Arc::new(Mutex::new(Vec::new())), Vec::new()), Arc::new(Mutex::new(Vec::new())));
    let data = std::env::temp_dir().join(format!("ectomatter-core-lcd-{}", std::process::id()));
    let core = Core::start(&core_dir(), data.clone(), Box::new(One(Some(Box::new(editor))))).unwrap();
    initialize(&core, serde_json::json!({ "backups": false })).unwrap();
    let rows: Vec<String> = ["CPU  40\u{b0}C   5%", "GPU  38C   2%", "\u{2588}\u{2588}\u{2588} RAM 8.1/31 GB", "VRAM 2.0/31 GB      x"].map(String::from).to_vec();
    core.call("displays/show", &serde_json::json!({ "rows": rows })).unwrap();
    core.call("displays/hand-back", &Value::Null).unwrap();
    let _ = std::fs::remove_dir_all(&data);
    let s = sent.lock().unwrap();
    assert_eq!(s.len(), 2);
    assert_eq!(s[0], frame(&rows, 1).to_vec(), "the rows as the player sent them");
    assert_eq!(s[1], frame(&[], 0).to_vec(), "handed back as the player did");
}

/// A picture goes to the keyboard in report 10's pieces (custom firmware
/// build 5 on): all eight the first time; after that only the pieces that
/// changed and piece 7, which puts it on the screen; all eight again after
/// text, which the firmware shows in the picture's place. A picture of the
/// wrong size is refused with nothing sent.
#[test]
fn the_z10_core_shows_a_picture_piece_by_piece() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let editor = Sent(sent.clone(), Clock(Arc::new(Mutex::new(Vec::new())), Vec::new()), Arc::new(Mutex::new(Vec::new())));
    let data = std::env::temp_dir().join(format!("ectomatter-core-dots-{}", std::process::id()));
    let core = Core::start(&core_dir(), data.clone(), Box::new(One(Some(Box::new(editor))))).unwrap();
    initialize(&core, serde_json::json!({ "backups": false })).unwrap();
    let d = &described()["capabilities"]["displays"][0]["dots"];
    assert_eq!(d["size"], serde_json::json!([160, 32]), "the screen says its size in dots");
    let hex = |p: &[u8]| p.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut pic = vec![0u8; 640];
    pic[0] = 0x80; // the top left dot
    let pieces = |s: &[Vec<u8>]| s.iter().map(|r| (r[0], r[3], r[4])).collect::<Vec<_>>();
    core.call("displays/show", &serde_json::json!({ "dots": hex(&pic) })).unwrap();
    {
        let s = sent.lock().unwrap();
        assert_eq!(pieces(&s), (0..8).map(|n| (10, 2, n)).collect::<Vec<_>>(), "all eight pieces, in order");
        assert_eq!(s[0][8], 0x80, "the top left dot is the first column's top bit");
        assert_eq!(s[0][7], 0x80, "the checksum makes the columns sum to zero");
    }
    sent.lock().unwrap().clear();
    pic[20 * 31 + 19] = 0x01; // the bottom right dot: piece 7
    pic[20 * 12] = 0x80; // a dot in row 1 of cells, left half: piece 2
    core.call("displays/show", &serde_json::json!({ "dots": hex(&pic) })).unwrap();
    assert_eq!(pieces(&sent.lock().unwrap()), [(10, 2, 2), (10, 2, 7)], "only what changed, then piece 7");
    sent.lock().unwrap().clear();
    core.call("displays/show", &serde_json::json!({ "rows": ["TEXT"] })).unwrap();
    core.call("displays/show", &serde_json::json!({ "dots": hex(&pic) })).unwrap();
    assert_eq!(sent.lock().unwrap().len(), 9, "text, then the whole picture again");
    sent.lock().unwrap().clear();
    assert!(core.call("displays/show", &serde_json::json!({ "dots": "00ff" })).is_err(), "a picture of the wrong size is refused");
    assert!(sent.lock().unwrap().is_empty(), "and nothing is sent for it");
    let _ = std::fs::remove_dir_all(&data);
}

/// The screen's contrast and inversion go as report 4's command 0x43
/// (custom firmware build 6 on): the contrast in its fifth byte, inverted in
/// the sixth; a contrast past the panel's 63 is refused with nothing sent; and
/// the description says where the keyboard starts the contrast, the contrast
/// suggested, and that the screen forgets both when unplugged.
#[test]
fn the_z10_core_sets_the_screens_contrast_and_inversion() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let editor = Sent(sent.clone(), Clock(Arc::new(Mutex::new(Vec::new())), Vec::new()), Arc::new(Mutex::new(Vec::new())));
    let data = std::env::temp_dir().join(format!("ectomatter-core-adjust-{}", std::process::id()));
    let core = Core::start(&core_dir(), data.clone(), Box::new(One(Some(Box::new(editor))))).unwrap();
    initialize(&core, serde_json::json!({ "backups": false })).unwrap();
    let a = &described()["capabilities"]["displays"][0]["adjust"];
    assert_eq!((a["contrast"]["max"].as_u64(), a["contrast"]["default"].as_u64(), a["contrast"]["suggested"].as_u64(), a["invert"].as_bool(), a["forgets"].as_bool()), (Some(63), Some(4), Some(10), Some(true), Some(true)));
    assert_eq!(core.call("displays/adjust", &serde_json::json!({ "contrast": 20, "invert": true })).unwrap(), serde_json::json!(true));
    let last = sent.lock().unwrap().last().cloned().unwrap();
    assert_eq!(&last[..7], &[4, 0xEA, 0x02, 0x43, 20, 1, 0]);
    sent.lock().unwrap().clear();
    assert!(core.call("displays/adjust", &serde_json::json!({ "contrast": 64 })).is_err());
    assert!(sent.lock().unwrap().is_empty(), "nothing sent for a contrast the panel doesn't take");
    let _ = std::fs::remove_dir_all(&data);
}

/// A fake Z10 that answers as a recorded exchange did, taking `delay`
/// over each answer as a keyboard takes time, and keeps the preview's
/// frames (reports 6 and 7) with when each was sent.
struct Recorded {
    answers: std::collections::HashMap<Vec<u8>, Vec<u8>>,
    pending: Option<Vec<u8>>,
    delay: Duration,
    frames: Arc<Mutex<Vec<(Instant, Vec<u8>)>>>,
}

impl Hid for Recorded {
    fn send_feature(&mut self, report: &[u8]) -> Result<(), String> {
        if report[0] == 6 || report[0] == 7 {
            self.frames.lock().unwrap().push((Instant::now(), report.to_vec()));
        } else {
            self.pending = Some(self.answers.get(report).cloned().ok_or("a report the recording never sent")?);
        }
        Ok(())
    }
    fn get_feature(&mut self, _: u8, _: usize) -> Result<Vec<u8>, String> {
        std::thread::sleep(self.delay);
        self.pending.clone().ok_or_else(|| "nothing asked".to_string())
    }
    fn write(&mut self, _: &[u8]) -> Result<usize, String> {
        Ok(0)
    }
    fn read(&mut self, _: u32) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

/// A preview asked for in the middle of a whole read (which takes a
/// keyboard over half a second) reaches the keys between two of the
/// read's exchanges, not after the read; it shows the moment of the
/// effect the screen asked for; and the read gives what it gave alone.
#[test]
fn a_preview_goes_out_during_a_whole_read() {
    let root = core_dir().join("parity");
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(root.join("vectors.json.gz")).unwrap()).read_to_string(&mut text).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    let case = v["device"]["editor"].as_array().unwrap().iter().find(|c| c["name"] == "state").unwrap().clone();
    let log: Log = Arc::new(Mutex::new(case["log"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_string(), unhex(e[1].as_str().unwrap()))).collect()));
    reads_once(&log);
    let entries: Vec<_> = log.lock().unwrap().iter().cloned().collect();
    let answers = entries.chunks(2).map(|p| (p[0].1.clone(), p[1].1.clone())).collect();
    let frames = Arc::new(Mutex::new(Vec::new()));
    let fake = Recorded { answers, pending: None, delay: Duration::from_millis(20), frames: frames.clone() };
    let data = std::env::temp_dir().join(format!("ectomatter-core-during-{}", std::process::id()));
    let core = Core::start(&core_dir(), data.clone(), Box::new(One(Some(Box::new(fake))))).unwrap();
    initialize(&core, serde_json::json!({ "backups": false })).unwrap();
    let reader = core.clone();
    let read = std::thread::spawn(move || {
        let t = Instant::now();
        (reader.call("device/read", &Value::Null), t.elapsed())
    });
    std::thread::sleep(Duration::from_millis(100));
    let asked = Instant::now();
    let wave = serde_json::json!({ "keys": { "effect": "wave", "effects": { "wave": { "cycle": 1000 } } } });
    core.call("lighting/preview", &serde_json::json!({ "lighting": wave, "tab": "test", "t": 5000 })).unwrap();
    let answered = asked.elapsed();
    let (state, took) = read.join().unwrap();
    core.call("lighting/preview/stop", &serde_json::json!({ "tab": "test" })).unwrap();
    let _ = std::fs::remove_dir_all(&data);
    let f = frames.lock().unwrap().clone();
    let first = f.iter().find(|(_, b)| b[0] == 7 && b[3] == 1).expect("a wave frame");
    let late = first.0 - asked;
    let phase = u16::from_le_bytes([first.1[7], first.1[8]]);
    eprintln!("the read took {took:?}; the preview was answered in {answered:?}, and its first frame went out {late:?} after it was asked, at {phase} ms into the cycle");
    assert!(took > Duration::from_millis(400), "the read took {took:?}, too quick to test with");
    assert!(first.0 < asked + took, "the first frame waited for the read");
    assert!(late < Duration::from_millis(60), "the first frame went out {late:?} after it was asked");
    assert!(answered < Duration::from_millis(60), "the preview was answered {answered:?} after it was asked");
    assert!(phase < 60, "the frame is {phase} ms into the cycle, where the screen was at 0");
    let mut state = state.unwrap();
    state["live"] = case["result"]["live"].clone();
    assert_eq!(state, shared_state(&case["result"]));
}

/// A fake Z10 that keeps every report sent to it, answering reads as
/// `Clock` does.
struct Sent(Arc<Mutex<Vec<Vec<u8>>>>, Clock, Arc<Mutex<Vec<Instant>>>);

impl Hid for Sent {
    fn send_feature(&mut self, report: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().push(report.to_vec());
        self.2.lock().unwrap().push(Instant::now());
        self.1.send_feature(report)
    }
    fn get_feature(&mut self, report_id: u8, len: usize) -> Result<Vec<u8>, String> {
        self.1.get_feature(report_id, len)
    }
    fn write(&mut self, r: &[u8]) -> Result<usize, String> {
        self.1.write(r)
    }
    fn read(&mut self, t: u32) -> Result<Vec<u8>, String> {
        self.1.read(t)
    }
}

/// Off previewed after Wave: the keys stay in the preview, every one
/// black, and the frame that leaves the preview (which showed the stored
/// lighting) is not sent again after the switch. The switch goes out at
/// once, not at the next beat.
#[test]
fn off_previews_every_key_black() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let data = std::env::temp_dir().join(format!("ectomatter-core-off-{}", std::process::id()));
    let when = Arc::new(Mutex::new(Vec::new()));
    let fake = Sent(sent.clone(), Clock(Arc::new(Mutex::new(Vec::new())), Vec::new()), when.clone());
    let core = Core::start(&core_dir(), data.clone(), Box::new(One(Some(Box::new(fake))))).unwrap();
    initialize(&core, serde_json::json!({ "backups": false })).unwrap();
    let wave = serde_json::json!({ "keys": { "effect": "wave", "effects": { "wave": { "cycle": 1000 } } } });
    core.call("lighting/preview", &serde_json::json!({ "lighting": wave, "tab": "test" })).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    // just after a beat, so the next is most of a beat away
    let n = sent.lock().unwrap().len();
    while sent.lock().unwrap().len() == n {
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(3));
    let before = sent.lock().unwrap().len();
    let asked = Instant::now();
    let r = core.call("lighting/preview", &serde_json::json!({ "lighting": { "keys": { "effect": "off" } }, "tab": "test" })).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let after: Vec<Vec<u8>> = sent.lock().unwrap()[before..].to_vec();
    let switched = when.lock().unwrap()[before] - asked;
    let _ = std::fs::remove_dir_all(&data);
    assert_eq!(r["mode"], "keys");
    eprintln!("the switch to Off went out {switched:?} after it was asked");
    assert!(switched < Duration::from_millis(25), "the switch went out {switched:?} after it was asked");
    // the switch: leave the effect, then nothing but black keys
    assert_eq!(after[0][..4], [6, 0xEA, 0x02, 0], "stop the key stream first");
    assert_eq!(after[1][..4], [7, 0xEA, 0x02, 0], "leave the effect");
    let keys = &after[2..];
    assert!(keys.len() > 4, "{} frames of keys in 300 ms", keys.len());
    for k in keys {
        assert_eq!(k[..4], [6, 0xEA, 0x02, 1], "a key frame");
        assert_eq!(k.len(), 8 + 4 * evga_z10::protocol::NKEYS);
        assert!(k[8..].chunks(4).all(|c| c[1..] == [0, 0, 0]), "every key black");
    }
}

/// The preview's beat as the module keeps it, on Ectomatter's timer: a frame
/// every 40 ms, as the keyboard code's own thread sends them. Prints the
/// spacing; fails if the frames come more than 5 ms late on average.
#[test]
fn the_preview_keeps_its_beat() {
    let frames = Arc::new(Mutex::new(Vec::new()));
    let data = std::env::temp_dir().join(format!("ectomatter-core-beat-{}", std::process::id()));
    let core = Core::start(&core_dir(), data.clone(), Box::new(One(Some(Box::new(Clock(frames.clone(), Vec::new())))))).unwrap();
    initialize(&core, serde_json::json!({ "backups": false })).unwrap();
    let lighting = serde_json::json!({ "mode": "breathing", "breathing": { "speed": 2, "colors": [{ "brightness": 255, "color": [255, 0, 0] }] } });
    core.call("lighting/preview", &serde_json::json!({ "lighting": evga_z10::shared::lighting_of(&lighting), "tab": "test" })).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    core.call("lighting/preview/stop", &serde_json::json!({ "tab": "test" })).unwrap();
    let spacing = |f: &[Instant]| {
        let gaps: Vec<f64> = f.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0).collect();
        (gaps.iter().sum::<f64>() / gaps.len() as f64, gaps.iter().cloned().fold(0.0, f64::max), gaps.iter().cloned().fold(f64::MAX, f64::min))
    };
    let f = frames.lock().unwrap().clone();
    let (mean, worst, least) = spacing(&f);
    eprintln!("module: {} frames, {mean:.2} ms apart on average, {least:.2} to {worst:.2} ms", f.len());
    // the keyboard code's own thread, on the same fake keyboard, for comparison
    struct Kept(Clock);
    impl evga_z10::Transport for Kept {
        fn set_feature(&mut self, b: &[u8]) -> evga_z10::Result<()> {
            self.0.send_feature(b).map_err(evga_z10::Error::Link)
        }
        fn get_feature(&mut self, rid: u8, len: usize) -> evga_z10::Result<Vec<u8>> {
            self.0.get_feature(rid, len).map_err(evga_z10::Error::Link)
        }
        fn path(&self) -> String {
            "fake".into()
        }
    }
    let native = Arc::new(Mutex::new(Vec::new()));
    let n2 = native.clone();
    let opener: evga_z10::conn::Opener = Arc::new(move || Ok(evga_z10::Z10::new(Box::new(Kept(Clock(n2.clone(), Vec::new()))) as Box<dyn evga_z10::Transport>)));
    let kb = evga_z10::Keyboard::new(evga_z10::Conn::new(opener), None);
    kb.preview(&serde_json::json!({ "lighting": lighting, "tab": "test" })).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    kb.preview(&serde_json::json!({ "stop": true, "tab": "test" })).unwrap();
    let g = native.lock().unwrap().clone();
    let (nmean, nworst, nleast) = spacing(&g);
    eprintln!("thread: {} frames, {nmean:.2} ms apart on average, {nleast:.2} to {nworst:.2} ms", g.len());
    let _ = std::fs::remove_dir_all(&data);
    assert!(f.len() > 40, "{} frames in 2.1 s", f.len());
    assert!((mean - nmean).abs() < 2.0, "the module {mean:.2} ms apart, the thread {nmean:.2}");
}

