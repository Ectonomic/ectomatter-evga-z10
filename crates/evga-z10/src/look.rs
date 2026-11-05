//! How the keys' lighting looks, moment by moment (`lighting/look`,
//! docs/core-protocol.md, section 5): each lit key's color and strength as the
//! keyboard's firmware plays the effect the profile holds, for Ectomatter to
//! draw its picture of the keyboard. The firmware plays it on the keyboard
//! itself; this is the same effect worked out on the computer, from the
//! keys' places in the keyboard's description file (device.json) and the
//! effect's settings, so the picture and the keyboard agree.
//!
//! Stars and Reactive are not the same from one asking to the next: Stars
//! twinkles at random, and Reactive flashes the keys that were pressed in the
//! colors it takes in turn. So the look keeps what it has chosen (the stars
//! and the colors of the presses it has seen), and a run of moments asked for
//! again from an earlier one takes the stars back to how they stood there.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::shared::{self, KEYS};

/// A control with a place in the keyboard's reports and a box on its drawing.
struct Key {
    pos: u32,
    id: String,
    cx: f64,
    cy: f64,
    /// whether a light sits behind it
    led: bool,
}

/// How far, in the drawing's units, a key is from the one pressed for Reactive
/// to light it too, when it lights the keys around.
const NEIGHBORS: f64 = 34.0;
/// How wide the keyboard is taken to be against its height, for the Spiral's
/// turn to go round the keys as a circle, not an oval.
const ASPECT: f64 = 2.2;
/// How often a frame of Stars lets a new star twinkle on.
const TWINKLE: f64 = 0.35;
/// How many frames' states are kept for a run asked for again from before.
const KEPT: usize = 512;
/// Where the stars' random numbers begin.
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
/// The keyboard's brightness, 0 to 255, as a share.
const FULL: f64 = 255.0;

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn rgb(v: &Value) -> [f64; 3] {
    [f(&v[0]), f(&v[1]), f(&v[2])]
}

/// What the stars have chosen so far: the random numbers' state, and each
/// star that twinkles, by its key's place, with when it began and its color.
#[derive(Clone)]
struct Sky {
    rng: u64,
    stars: HashMap<u32, (f64, [f64; 3])>,
}

impl Sky {
    fn new() -> Sky {
        Sky { rng: SEED, stars: HashMap::new() }
    }

    /// A random number from 0 to 1. (An xorshift: the twinkle needs no better.)
    fn random(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The color a press was given and the keys it lights, by their places.
type Flash = (usize, [f64; 3], Vec<u32>);

pub struct Looks {
    keys: Vec<Key>,
    /// the middle of the keys' middles, and their span: width, height, left, top
    center: (f64, f64),
    span: [f64; 4],
    /// the keys' zones: each one's bit, the places of the keys it lights, and whether it lights them all
    zones: Vec<(u8, Vec<u32>, bool)>,
    /// the keys' effects, as the keyboard describes them (`capabilities`)
    effects: Value,
    sky: Sky,
    /// the sky as it stood before the oldest moment kept in `past`
    base: Sky,
    /// the sky after each moment played, oldest first
    past: Vec<(f64, Sky)>,
    /// the color Reactive gave the last press, by its place in the colors
    turn: usize,
    /// each press the look has seen, by its control and its moment: what it was given, or none for one it lit nothing
    presses: HashMap<(String, u64), Option<Flash>>,
}

impl Looks {
    /// The look of the keyboard its description file (device.json, read) describes.
    pub fn new(device: &Value) -> Looks {
        let keys: Vec<Key> = device["controls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let (pos, b) = (c["pos"].as_u64()? as u32, c["box"].as_array()?);
                let id = c["id"].as_str()?.to_string();
                let (x, y, w, h) = (f(&b[0]), f(&b[1]), f(&b[2]), f(&b[3]));
                Some(Key { pos, id, cx: x + w / 2.0, cy: y + h / 2.0, led: c["lit"] != false })
            })
            .collect();
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for k in &keys {
            x0 = x0.min(k.cx);
            x1 = x1.max(k.cx);
            y0 = y0.min(k.cy);
            y1 = y1.max(k.cy);
        }
        Looks {
            keys,
            center: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            span: [x1 - x0, y1 - y0, x0, y0],
            zones: shared::zones(),
            effects: shared::effects(),
            sky: Sky::new(),
            base: Sky::new(),
            past: Vec::new(),
            turn: 0,
            presses: HashMap::new(),
        }
    }

    /// The keys the zones `zone` (their bits) light, by their places; none for every key.
    fn zone_set(&self, zone: u8) -> Option<Vec<u32>> {
        if self.zones.iter().any(|(bit, _, whole)| *whole && zone & bit != 0) {
            return None;
        }
        let mut s = Vec::new();
        for (bit, list, _) in &self.zones {
            if zone & bit != 0 {
                s.extend(list.iter().copied());
            }
        }
        Some(s)
    }

    /// What an effect's setting says of itself in the description, or null.
    fn setting(&self, effect: &str, id: &str, what: &str) -> &Value {
        let e = self.effects.as_array().and_then(|a| a.iter().find(|e| e["id"] == effect));
        e.map_or(&Value::Null, |e| &e["params"][id][what])
    }

    /// The colors an effect's settings hold, as many as its colors setting
    /// shows (`count`).
    fn colors(&self, mode: &str, e: &Value) -> Vec<[f64; 3]> {
        let n = self.setting(mode, "colors", "count").as_u64().unwrap_or(0) as usize;
        e["colors"].as_array().map(|a| a.iter().take(n).map(|c| rgb(&c["color"])).collect()).unwrap_or_default()
    }

    /// How long a press plays for under an effect's settings, in milliseconds.
    fn lasts(e: &Value) -> f64 {
        (f(&e["shift"]) * 3.0).max(250.0)
    }

    /// Take the stars back to how they stood before moment `t`, and forget
    /// moments from then on.
    fn rewind(&mut self, t: f64) {
        self.past.retain(|(m, _)| *m < t);
        if let Some((_, sky)) = self.past.last() {
            self.sky = sky.clone();
        } else {
            self.sky = self.base.clone();
        }
    }

    /// Begin the effect again: no star twinkling, no press remembered.
    fn start_over(&mut self) {
        self.sky.stars.clear();
        self.base = self.sky.clone();
        self.past.clear();
        self.presses.clear();
    }

    /// Give each press the look has not seen the color it flashes and the keys
    /// it lights, as Reactive does when it is pressed. Those no longer asked
    /// about are forgotten.
    fn flashes(&mut self, mode: &str, l: &Value, presses: &[(String, f64)]) -> Vec<(f64, [f64; 3], Vec<u32>)> {
        let reactive = mode == shared::REACTIVE;
        self.presses.retain(|k, _| presses.iter().any(|(c, at)| *c == k.0 && at.to_bits() == k.1));
        if !reactive {
            return Vec::new();
        }
        let e = &l[mode];
        let cols = self.colors(mode, e);
        let mut out = Vec::new();
        for (control, at) in presses {
            let key = (control.clone(), at.to_bits());
            if !self.presses.contains_key(&key) {
                let given = if cols.is_empty() {
                    None
                } else {
                    self.turn = (self.turn + 1) % cols.len();
                    let c = cols[self.turn];
                    self.keys.iter().find(|k| k.id == *control).map(|k| {
                        let sub = e["submode"].as_u64().unwrap_or(0);
                        let hit: Vec<u32> = if (if sub > 3 { 0 } else { sub }) == 2 {
                            self.keys.iter().filter(|o| (o.cx - k.cx).abs() < NEIGHBORS && (o.cy - k.cy).abs() < NEIGHBORS).map(|o| o.pos).collect()
                        } else {
                            vec![k.pos]
                        };
                        (self.turn, c, hit)
                    })
                };
                self.presses.insert(key.clone(), given);
            }
            if let Some(Some((_, c, hit))) = self.presses.get(&key) {
                out.push((*at, *c, hit.clone()));
            }
        }
        out
    }

    /// The call `lighting/look {light, lighting, at, presses, restart}`: the
    /// light's lighting as the profile keeps it, the moments (milliseconds,
    /// in order) to look at, and the presses Reactive plays from; each
    /// moment's lit keys by their ids, and whether the lighting moves on.
    pub fn answer(&mut self, p: &Value) -> Result<Value, String> {
        let light = p["light"].as_str().unwrap_or("");
        if light != KEYS {
            return Err(format!("The EVGA Z10 RGB has no look for {}.", if light.is_empty() { "a light without a name" } else { light }));
        }
        let moments: Vec<f64> = p["at"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        if moments.is_empty() {
            return Err("A look needs the moments to look at (at).".into());
        }
        let lighting = &p["lighting"];
        let mode = match lighting["effect"].as_str().unwrap_or("") {
            "" => "off",
            m => m,
        };
        let l = &lighting["effects"];
        let presses: Vec<(String, f64)> = p["presses"].as_array().into_iter().flatten().filter_map(|x| Some((x["control"].as_str()?.to_string(), x["at"].as_f64()?))).collect();
        if p["restart"] == true {
            self.start_over();
        }
        self.rewind(moments[0]);
        let flashes = self.flashes(mode, l, &presses);
        // (an effect that doesn't move, and a Reactive with nothing pressed, are one moment for good)
        let last = moments[moments.len() - 1];
        let lasts = Self::lasts(&l[mode]);
        let playing = flashes.iter().any(|(at, _, _)| (last - at) / lasts < 1.0);
        let moves = match mode {
            "breathing" | "pulse" | "spiral" | "wave" | "stars" => true,
            shared::REACTIVE => playing,
            _ => false,
        };
        let any = flashes.iter().any(|(at, _, _)| (moments[0] - at) / lasts < 1.0);
        let moments = if moves || any { &moments[..] } else { &moments[..1] };
        let mut frames = Vec::new();
        for &t in moments {
            let colors = self.frame(l, mode, t, &flashes);
            if mode == "stars" {
                self.past.push((t, self.sky.clone()));
            }
            let mut lit = serde_json::Map::new();
            for k in self.keys.iter().filter(|k| k.led) {
                if let Some(c) = colors.get(&k.pos).filter(|c| c.iter().any(|v| *v != 0.0)) {
                    lit.insert(k.id.clone(), json!(c));
                }
            }
            frames.push(json!({ "at": t, "controls": lit }));
        }
        if self.past.len() > KEPT {
            let gone = self.past.len() - KEPT;
            self.base = self.past[gone - 1].1.clone();
            self.past.drain(..gone);
        }
        let mut out = json!({ "frames": frames, "moves": moves });
        if mode == shared::REACTIVE {
            out["press_ms"] = json!(lasts);
        }
        Ok(out)
    }

    /// Each lit key's color and strength at moment `t` (ms) for an effect, `l`
    /// every effect's settings as the profile keeps them.
    fn frame(&mut self, l: &Value, mode: &str, t: f64, flashes: &[(f64, [f64; 3], Vec<u32>)]) -> HashMap<u32, [f64; 4]> {
        if mode == "stars" && self.sky.random() < TWINKLE {
            let i = (self.sky.random() * self.keys.len() as f64) as usize % self.keys.len();
            let pos = self.keys[i].pos;
            if !self.sky.stars.contains_key(&pos) {
                let c = [80.0 + (self.sky.random() * 176.0).floor(), 80.0 + (self.sky.random() * 176.0).floor(), 80.0 + (self.sky.random() * 176.0).floor()];
                self.sky.stars.insert(pos, (t, c));
            }
        }
        let used = if mode == "off" { "static" } else { mode };
        let e = &l[used];
        let whole = self.setting(used, "zone", "default").as_u64().unwrap_or(0);
        let in_zone = self.zone_set(e["zone"].as_u64().unwrap_or(whole) as u8);
        let cols = self.colors(used, e);
        let bri = e["colors"][0]["brightness"].as_f64().or(e["brightness"].as_f64()).unwrap_or(FULL) / FULL;
        let cycle = f(&e["cycle"]).max(1.0);
        let mut live: HashMap<u32, (f64, [f64; 3])> = HashMap::new();
        for (at, c, hit) in flashes {
            for p in hit {
                live.insert(*p, (*at, *c));
            }
        }
        let mut out = HashMap::new();
        let keys: Vec<(u32, f64, f64)> = self.keys.iter().filter(|k| k.led).map(|k| (k.pos, k.cx, k.cy)).collect();
        for (pos, cx, cy) in keys {
            if in_zone.as_ref().is_some_and(|z| !z.contains(&pos)) {
                out.insert(pos, [0.0; 4]);
                continue;
            }
            let (mut c, mut a) = ([0.0; 3], 0.0);
            match mode {
                "static" => {
                    c = rgb(&e["color"]);
                    a = f(&e["brightness"]) / FULL;
                }
                "breathing" => {
                    let u = (t % (2.0 * cycle)) / cycle;
                    let which = if u < 1.0 { 0 } else { 1 };
                    c = rgb(&e["colors"][which]["color"]);
                    a = (std::f64::consts::PI * (u % 1.0)).sin().powi(2) * bri;
                }
                "pulse" => {
                    // As the keyboard's own Pulse draws it (its firmware at
                    // 0xC7FC): each color for its share of the cycle, then
                    // straight to the next, with no fade and nothing between;
                    // in a random order, a random color each step. (The
                    // profile's background and hold times are stored, but the
                    // keyboard never reads them.)
                    let most = self.setting(used, "colors", "count").as_u64().unwrap_or(0) as usize;
                    let n = (e["count"].as_u64().filter(|c| *c > 0).unwrap_or(most as u64) as usize).clamp(1, most.max(1));
                    let step = cycle / n as f64;
                    let k = (t / step).floor() as u64;
                    c = if e["random"].as_u64().unwrap_or(0) != 0 { random_color(k) } else { cols.get(k as usize % n).copied().unwrap_or([FULL; 3]) };
                    a = bri;
                }
                "spiral" => {
                    let ang = (cy - self.center.1).atan2((cx - self.center.0) / ASPECT) / (2.0 * std::f64::consts::PI);
                    let dir = if e["direction"] == 1 { -1.0 } else { 1.0 };
                    let rgbs = if cols.is_empty() { vec![[255.0, 0.0, 0.0], [0.0, 255.0, 0.0], [0.0, 0.0, 255.0]] } else { cols.clone() };
                    c = ramp(&rgbs, ang + dir * t / cycle);
                    a = bri;
                }
                "wave" => {
                    let d = e["direction"].as_u64().unwrap_or(0);
                    let d = if d > 3 { 0 } else { d };
                    let along = if d >= 2 { (cx - self.span[2]) / self.span[0] } else { (cy - self.span[3]) / self.span[1] };
                    let sign = if d == 1 || d == 2 { -1.0 } else { 1.0 };
                    c = ramp(&cols, sign * along + t / cycle);
                    a = bri;
                }
                "stars" => {
                    if let Some(&(st, sc)) = self.sky.stars.get(&pos) {
                        let uu = (t - st) / cycle;
                        if uu < 1.0 {
                            c = sc;
                            a = (std::f64::consts::PI * uu).sin() * f(&e["brightness"]) / FULL;
                        } else {
                            self.sky.stars.remove(&pos);
                        }
                    }
                }
                shared::REACTIVE => {
                    if let Some(&(at, fc)) = live.get(&pos) {
                        let uu = (t - at) / Self::lasts(e);
                        if uu < 1.0 {
                            c = fc;
                            a = (1.0 - uu) * bri;
                        }
                    }
                }
                _ => {}
            }
            out.insert(pos, [c[0], c[1], c[2], a]);
        }
        out
    }
}

/// A color for Pulse's step `k` in a random order: the same one for the
/// whole step, as the keyboard picks one as each step begins.
fn random_color(k: u64) -> [f64; 3] {
    let mut x = k.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    [(x & 0xff) as f64, ((x >> 8) & 0xff) as f64, ((x >> 16) & 0xff) as f64]
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// a loop of colors, `u` in [0, 1) around it
fn ramp(colors: &[[f64; 3]], u: f64) -> [f64; 3] {
    let n = colors.len();
    if n == 0 {
        return [0.0; 3];
    }
    let x = ((u % 1.0) + 1.0) % 1.0 * n as f64;
    let i = (x.floor() as usize).min(n - 1);
    mix(colors[i], colors[(i + 1) % n], x - i as f64)
}
