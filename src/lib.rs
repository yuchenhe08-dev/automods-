use std::sync::{Mutex, MutexGuard};
use mod_api::{
    ClientHost, ClientTickPreEvent, CrosshairTarget, EntityShadowsEvent, Flow, RenderLevelStage,
    RenderLevelStageEvent, RenderWeatherEvent, TickWeatherEffectsEvent, ViewBobbingEvent,
    WorldDepth, WorldLine, GuiRenderPostEvent, Hooks, KeyRegistration,
    MouseButtonPreEvent, Registrar, RegistrationContext, ScreenRenderPostEvent, SettingSpec,
    TouchInputEvent,
};

const ID: &str = "myclient";

const MODULES: [&str; 11] = [
    "信息显示",
    "坐标显示",
    "自动疾跑",
    "性能优化",
    "怪物方框",
    "方块高亮",
    "自动打怪",
    "自动换工具",
    "玩家方框",
    "自动换武器",
    "低血量警告",
];

const MOD_COUNT: usize = 11;

const HUD: usize = 0;
const COORDS: usize = 1;
const SPRINT: usize = 2;
const PERF: usize = 3;
const ESP: usize = 4;
const BLOCKS: usize = 5;
const ATTACK: usize = 6;
const AUTOTOOL: usize = 7;
const PLAYER_ESP: usize = 8;
const AUTOWEAPON: usize = 9;
const LOWHP_WARN: usize = 10;

// 模块之后 6 项：0=选方块, 1=优先, 2=距离, 3=冷却, 4=上一页, 5=下一页
const TOTAL_ITEMS: usize = MOD_COUNT + 6;
const PER_COL: usize = 6;
const PER_PAGE: usize = PER_COL * 2;

const RANGES: [f64; 3] = [2.0, 2.5, 3.0];
const COOLDOWNS: [u64; 3] = [650, 1000, 1600];
const RADIUS: i32 = 12;
const LAYERS: usize = 17;

const MENU_X: f32 = 8.0;
const MENU_Y: f32 = 40.0;
const MENU_W: f32 = 96.0;
const ROW_H: f32 = 18.0;

struct State {
    on: [bool; MOD_COUNT],
    low_hp_first: bool,
    range: usize,
    cooldown: usize,
    block: String,
    layers: [Vec<[i32; 3]>; LAYERS],
    layer: usize,
    mobs: Vec<[f64; 3]>,
    players: Vec<[f64; 3]>,
    target: Option<([f64; 3], f64, f64)>,
    last_attack: u64,
    last_tool_switch: u64,
    open: bool,
    page: usize,
    loaded: bool,
    dirty: bool,
    sprinting: bool,
    size: [f32; 2],
    screen_seen: u64,
    last_click: u64,
    frames: u32,
    fps: u32,
    fps_since: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    on: [
        true,  // HUD
        false, // COORDS
        false, // SPRINT
        false, // PERF
        false, // ESP
        false, // BLOCKS
        false, // ATTACK
        true,  // AUTOTOOL
        false, // PLAYER_ESP
        false, // AUTOWEAPON
        false, // LOWHP_WARN
    ],
    low_hp_first: false,
    range: 2,
    cooldown: 1,
    block: String::new(),
    layers: [const { Vec::new() }; LAYERS],
    layer: 0,
    mobs: Vec::new(),
    players: Vec::new(),
    target: None,
    last_attack: 0,
    last_tool_switch: 0,
    open: false,
    page: 0,
    loaded: false,
    dirty: false,
    sprinting: false,
    size: [0.0; 2],
    screen_seen: 0,
    last_click: 0,
    frames: 0,
    fps: 0,
    fps_since: 0,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn screen_up(host: &dyn ClientHost) -> bool {
    host.millis().saturating_sub(state().screen_seen) < 150
}

fn page_count() -> usize {
    (TOTAL_ITEMS + PER_PAGE - 1) / PER_PAGE
}

fn label(s: &State, idx: usize) -> String {
    if idx < MOD_COUNT {
        format!("{} {}", if s.on[idx] { "[开]" } else { "[关]" }, MODULES[idx])
    } else {
        match idx - MOD_COUNT {
            0 => "选取瞄准方块".to_string(),
            1 => format!("优先: {}", if s.low_hp_first { "残血" } else { "最近" }),
            2 => format!("距离: {:.1}", RANGES[s.range]),
            3 => format!("冷却: {}ms", COOLDOWNS[s.cooldown]),
            4 => "上一页".to_string(),
            5 => "下一页".to_string(),
            _ => String::new(),
        }
    }
}

fn item_pos(i: usize) -> [f32; 2] {
    let col = (i / PER_COL) as f32;
    let row = (i % PER_COL + 1) as f32;
    [MENU_X + col * (MENU_W + 4.0), MENU_Y + row * ROW_H]
}

fn inside(p: [f32; 2], at: [f32; 2]) -> bool {
    p[0] >= at[0] && p[0] <= at[0] + MENU_W && p[1] >= at[1] && p[1] < at[1] + ROW_H
}

fn block_name(host: &dyn ClientHost, pos: [i32; 3]) -> Option<String> {
    let level = host.level(host.dimension())?;
    let text = level.block_state(host, pos).and_then(|st| host.block_state_string(st))?;
    Some(text.split('[').next().unwrap_or("").to_string())
}

fn pick_block(host: &dyn ClientHost) {
    if let Some(CrosshairTarget::Block { pos, .. }) = host.crosshair_target() {
        if let Some(name) = block_name(host, [pos.x, pos.y, pos.z]) {
            let mut s = state();
            s.block = name;
            s.on[BLOCKS] = true;
            s.layers.iter_mut().for_each(Vec::clear);
        }
    }
}

fn required_tool(block: &str) -> &'static str {
    let b = block.to_lowercase();
    if b.contains("log")
        || b.contains("wood")
        || b.contains("plank")
        || b.contains("stem")
        || b.contains("bamboo")
        || b.contains("chest")
        || b.contains("table")
        || b.contains("fence")
        || b.contains("door")
    {
        "axe"
    } else if b.contains("dirt")
        || b.contains("grass_block")
        || b.contains("sand")
        || b.contains("gravel")
        || b.contains("clay")
        || b.contains("snow")
        || b.contains("soul_sand")
        || b.contains("mud")
    {
        "shovel"
    } else if b.contains("leaves")
        || b.contains("hay")
        || b.contains("wool")
        || b.contains("web")
        || b.contains("wheat")
        || b.contains("crop")
    {
        "hoe"
    } else {
        "pickaxe"
    }
}

fn item_tool_score(dbg: &str, want: &str) -> f32 {
    let d = dbg.to_lowercase();
    let has = |name: &str| d.contains(name);

    let is_pick = has("pickaxe");
    let is_axe = has("axe") && !is_pick;
    let is_shovel = has("shovel") || has("spade");
    let is_hoe = has("hoe");
    let is_sword = has("sword");

    let matches = match want {
        "pickaxe" => is_pick,
        "axe" => is_axe,
        "shovel" => is_shovel,
        "hoe" => is_hoe || is_sword,
        _ => false,
    };
    if !matches {
        return 0.0;
    }

    if has("gold") || has("golden") {
        12.0
    } else if has("netherite") {
        9.0
    } else if has("diamond") {
        8.0
    } else if has("iron") {
        6.0
    } else if has("stone") {
        4.0
    } else if has("wood") || has("wooden") {
        2.0
    } else {
        3.0
    }
}

fn item_weapon_score(dbg: &str) -> f32 {
    let d = dbg.to_lowercase();
    let has = |name: &str| d.contains(name);

    let is_sword = has("sword");
    let is_axe = has("axe") && !has("pickaxe");
    if !is_sword && !is_axe {
        return 0.0;
    }

    let base = if has("netherite") {
        10.0
    } else if has("diamond") {
        9.0
    } else if has("iron") {
        7.0
    } else if has("stone") {
        5.0
    } else if has("gold") || has("golden") {
        4.0
    } else if has("wood") || has("wooden") {
        3.0
    } else {
        2.0
    };

    if is_sword { base + 0.5 } else { base }
}

fn switch_hotbar(host: &mut dyn ClientHost, slot: usize) {
    if slot < 9 {
        let _ = host.select_hotbar_slot(slot as u8);
    }
}

fn auto_tool(host: &mut dyn ClientHost) {
    if screen_up(host) {
        return;
    }

    let Some(CrosshairTarget::Block { pos, .. }) = host.crosshair_target() else {
        return;
    };
    let Some(level) = host.level(host.dimension()) else {
        return;
    };
    let Some(block_state) = level.block_state(host, [pos.x, pos.y, pos.z]) else {
        return;
    };
    let Some(block_id) = host.block_state_string(block_state) else {
        return;
    };
    let block_name = block_id.split('[').next().unwrap_or(&block_id).to_string();
    let want = required_tool(&block_name);

    let Some(player) = host.local_player() else {
        return;
    };
    let current = player.selected_slot(host).unwrap_or(0);
    let Some(inv) = player.inventory(host) else {
        return;
    };

    let mut best_slot = current;
    let mut best_score = 0.0_f32;

    for slot in 0..9 {
        let Some(stack) = inv.get(slot) else {
            continue;
        };
        if stack.count() == 0 {
            continue;
        }
        let dbg = format!("{:?}", stack);
        let score = item_tool_score(&dbg, want);
        if score > best_score {
            best_score = score;
            best_slot = slot;
        }
    }

    if best_score > 0.0 && best_slot != current {
        let now = host.millis();
        if now.saturating_sub(state().last_tool_switch) >= 200 {
            switch_hotbar(host, best_slot);
            state().last_tool_switch = now;
        }
    }
}

fn auto_weapon(host: &mut dyn ClientHost) {
    if screen_up(host) {
        return;
    }

    let Some(CrosshairTarget::Entity { entity, .. }) = host.crosshair_target() else {
        return;
    };
    let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    if !host.entity_type_is_enemy(&kind) {
        return;
    }

    let Some(player) = host.local_player() else {
        return;
    };
    let current = player.selected_slot(host).unwrap_or(0);
    let Some(inv) = player.inventory(host) else {
        return;
    };

    let mut best_slot = current;
    let mut best_score = 0.0_f32;

    for slot in 0..9 {
        let Some(stack) = inv.get(slot) else {
            continue;
        };
        if stack.count() == 0 {
            continue;
        }
        let dbg = format!("{:?}", stack);
        let score = item_weapon_score(&dbg);
        if score > best_score {
            best_score = score;
            best_slot = slot;
        }
    }

    if best_score > 0.0 && best_slot != current {
        let now = host.millis();
        if now.saturating_sub(state().last_tool_switch) >= 200 {
            switch_hotbar(host, best_slot);
            state().last_tool_switch = now;
        }
    }
}

fn scan_layer(host: &dyn ClientHost, me: [f64; 3]) {
    let (layer, wanted) = {
        let mut s = state();
        s.layer = (s.layer + 1) % LAYERS;
        (s.layer, s.block.clone())
    };
    if wanted.is_empty() {
        return;
    }
    let base = [me[0].floor() as i32, me[1].floor() as i32, me[2].floor() as i32];
    let y = base[1] + layer as i32 - (LAYERS / 2) as i32;
    let mut found = Vec::new();
    for x in base[0] - RADIUS..=base[0] + RADIUS {
        for z in base[2] - RADIUS..=base[2] + RADIUS {
            if found.len() < 16 && block_name(host, [x, y, z]).as_deref() == Some(wanted.as_str()) {
                found.push([x, y, z]);
            }
        }
    }
    state().layers[layer] = found;
}

fn scan_mobs(host: &dyn ClientHost, me: [f64; 3]) {
    let Some(list) = host.level(host.dimension()).and_then(|l| l.all_entities(host)) else {
        return;
    };
    let low_hp_first = state().low_hp_first;
    let mut mobs = Vec::new();
    let mut players = Vec::new();
    let mut best: Option<([f64; 3], f64, f64)> = None;

    for e in &list {
        let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
        let Some(p) = e.position(host) else {
            continue;
        };

        if kind.to_lowercase().contains("player") {
            if distance(me, p) > 0.5 && players.len() < 32 {
                players.push(p);
            }
            continue;
        }

        if !host.entity_type_is_enemy(&kind) {
            continue;
        }

        let dist = distance(me, p);
        if dist > 48.0 || mobs.len() >= 100 {
            continue;
        }
        let hp = host
            .living(*e)
            .and_then(|l| l.health(host))
            .map(|h| h as f64)
            .unwrap_or(0.0);
        mobs.push(p);

        let better = match best {
            None => true,
            Some((_, d, h)) => {
                if low_hp_first {
                    hp < h
                } else {
                    dist < d
                }
            }
        };
        if better {
            best = Some((p, dist, hp));
        }
    }

    let mut s = state();
    s.mobs = mobs;
    s.players = players;
    s.target = best;
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn can_attack(host: &dyn ClientHost, me: [f64; 3], range: f64) -> bool {
    let Some(CrosshairTarget::Entity { entity, .. }) = host.crosshair_target() else {
        return false;
    };
    let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    host.entity_type_is_enemy(&kind)
        && entity.position(host).is_some_and(|p| distance(me, p) <= range)
}

fn push_box(lines: &mut Vec<WorldLine>, min: [f64; 3], size: [f64; 3], color: u32) {
    let corner = |i: usize| {
        [
            min[0] + if i & 1 != 0 { size[0] } else { 0.0 },
            min[1] + if i & 2 != 0 { size[1] } else { 0.0 },
            min[2] + if i & 4 != 0 { size[2] } else { 0.0 },
        ]
    };
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                lines.push(WorldLine::new(
                    corner(i),
                    corner(i | bit),
                    color,
                    1.5,
                    WorldDepth::ThroughWalls,
                ));
            }
        }
    }
}

fn click(host: &dyn ClientHost, p: [f32; 2]) -> bool {
    if !host.playing() || screen_up(host) {
        return false;
    }

    let now = host.millis();
    let open = state().open;
    let page = state().page;

    let header = inside(p, [MENU_X, MENU_Y]);

    let mut clicked: Option<usize> = None;
    if open {
        let page_start = page * PER_PAGE;
        for i in 0..PER_PAGE {
            let idx = page_start + i;
            if idx >= TOTAL_ITEMS {
                break;
            }
            if inside(p, item_pos(i)) {
                clicked = Some(idx);
                break;
            }
        }
    }

    if !header && clicked.is_none() {
        return false;
    }
    if now.saturating_sub(state().last_click) <= 200 {
        return true;
    }
    state().last_click = now;

    match clicked {
        None => {
            let mut s = state();
            s.open = !s.open;
        }
        Some(idx) => {
            if idx < MOD_COUNT {
                let mut s = state();
                s.on[idx] = !s.on[idx];
            } else {
                match idx - MOD_COUNT {
                    0 => pick_block(host),
                    1 => {
                        let mut s = state();
                        s.low_hp_first = !s.low_hp_first;
                    }
                    2 => {
                        let mut s = state();
                        s.range = (s.range + 1) % RANGES.len();
                    }
                    3 => {
                        let mut s = state();
                        s.cooldown = (s.cooldown + 1) % COOLDOWNS.len();
                    }
                    4 => {
                        let mut s = state();
                        s.page = s.page.saturating_sub(1);
                    }
                    5 => {
                        let mut s = state();
                        let max = page_count().saturating_sub(1);
                        s.page = (s.page + 1).min(max);
                    }
                    _ => {}
                }
            }
        }
    }

    state().dirty = true;
    true
}

fn set_sprint(host: &mut dyn ClientHost, down: bool) {
    if host.set_mapping_down("key.sprint", down).is_err() {
        state().on[SPRINT] = false;
    }
}

#[derive(Default)]
struct MyClient;

#[mod_api::horizon_mod]
impl Hooks for MyClient {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let _ = r.register_setting(SettingSpec::toggle("state", "MyClient 配置", true));
        let _ = r.register_key_mapping(KeyRegistration::new("menu", "key.keyboard.c"));
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _e: &mut ClientTickPreEvent) {
        if host.consume_click(ID, "menu") && host.playing() {
            state().open = !state().open;
        }
        if !host.playing() {
            state().open = false;
            state().sprinting = false;
            return;
        }

        if !state().loaded {
            if let Some(text) = host.setting(ID, "state") {
                let v: Vec<&str> = text.split(';').collect();
                if v.len() == 5 {
                    let mut s = state();
                    for (i, c) in v[0].chars().take(MOD_COUNT).enumerate() {
                        s.on[i] = c == '1';
                    }
                    s.low_hp_first = v[1] == "1";
                    s.range = v[2].parse::<usize>().unwrap_or(2) % RANGES.len();
                    s.cooldown = v[3].parse::<usize>().unwrap_or(1) % COOLDOWNS.len();
                    s.block = v[4].to_string();
                }
            }
            state().loaded = true;
        }

        let save = {
            let mut s = state();
            let dirty = s.dirty;
            s.dirty = false;
            dirty.then(|| {
                let bits: String = s.on.iter().map(|b| if *b { '1' } else { '0' }).collect();
                let low = u8::from(s.low_hp_first);
                format!("{bits};{low};{};{};{}", s.range, s.cooldown, s.block)
            })
        };
        if let Some(text) = save {
            host.set_setting(ID, "state", &text);
        }

        if let Some(me) = host.local_player().and_then(|p| p.entity().position(host)) {
            let (on, range, wait, last) = {
                let s = state();
                (s.on, RANGES[s.range], COOLDOWNS[s.cooldown], s.last_attack)
            };

            if on[AUTOTOOL] {
                auto_tool(host);
            }
            if on[AUTOWEAPON] {
                auto_weapon(host);
            }
            if on[BLOCKS] {
                scan_layer(host, me);
            }
            if on[HUD] || on[ESP] || on[PLAYER_ESP] {
                scan_mobs(host, me);
            }

            let now = host.millis();
            if on[ATTACK]
                && now.saturating_sub(last) >= wait
                && !screen_up(host)
                && can_attack(host, me, range)
            {
                let _ = host.click_mapping("key.attack");
                state().last_attack = now;
            }
        }

        let forward = host
            .mapping_physical_down("key.forward")
            .ok()
            .flatten()
            .unwrap_or(false);
        let want = state().on[SPRINT] && forward && !screen_up(host);
        let owned = state().sprinting;
        let down = host
            .mapping("key.sprint")
            .ok()
            .flatten()
            .is_some_and(|m| m.down);
        if want && !down {
            state().sprinting = true;
            set_sprint(host, true);
        } else if !want && owned {
            state().sprinting = false;
            set_sprint(host, false);
            if host
                .mapping("key.sprint")
                .ok()
                .flatten()
                .is_some_and(|m| m.down)
            {
                set_sprint(host, true);
            }
        }
    }

    fn gui_render_post(&self, host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>) {
        if event.gui_hidden || !host.playing() || screen_up(host) {
            return;
        }

        let now = host.millis();
        let pc = page_count();
        let (on, open, fps, mut page) = {
            let mut s = state();
            s.size = event.batch.size();
            s.frames += 1;
            if now.saturating_sub(s.fps_since) >= 1000 {
                s.fps = s.frames;
                s.frames = 0;
                s.fps_since = now;
            }
            (s.on, s.open, s.fps, s.page)
        };
        page = page.min(pc.saturating_sub(1));

        if on[HUD] {
            let mut msg = format!("FPS: {fps}");
            if let Some(p) = host.local_player() {
                if let Some(hp) = host.living(p.entity()).and_then(|l| l.health(host)) {
                    msg.push_str(&format!("  生命: {hp:.0}"));
                }
                if let Some(food) = p.food(host) {
                    msg.push_str(&format!("  饥饿: {}", food.level));
                }
            }
            if let Some((_, dist, hp)) = state().target {
                let text = format!("目标: {dist:.1}m  生命 {hp:.0}");
                event.batch.text(&text, [8.0, 30.0], 0xFFFF7777, false);
            }
            event.batch.text(&msg, [8.0, 8.0], 0xFFFFFFFF, false);
        }

        if on[COORDS] {
            if let Some(cam) = host.camera() {
                let p = cam.position;
                let msg = format!("视角 X {:.1}  Y {:.1}  Z {:.1}", p[0], p[1], p[2]);
                event.batch.text(&msg, [8.0, 19.0], 0xFFFFFFFF, false);
            }
        }

        if on[LOWHP_WARN] {
            if let Some(p) = host.local_player() {
                if let Some(hp) = host.living(p.entity()).and_then(|l| l.health(host)) {
                    if hp < 8.0 {
                        let [sw, sh] = event.batch.size();
                        let red = 0x80FF0000;
                        let thick = 6.0;
                        event.batch.fill([0.0, 0.0, sw, thick], red);
                        event.batch.fill([0.0, sh - thick, sw, thick], red);
                        event.batch.fill([0.0, 0.0, thick, sh], red);
                        event.batch.fill([sw - thick, 0.0, thick, sh], red);
                        event.batch.text(
                            "低血量!",
                            [sw / 2.0 - 30.0, sh / 2.0 - 50.0],
                            0xFFFF4444,
                            false,
                        );
                    }
                }
            }
        }

        if on[HUD] && !open {
            if let Some(p) = host.local_player() {
                if let Some(inv) = p.inventory(host) {
                    let mut y = 52.0;
                    for slot in 0..9 {
                        let Some(stack) = inv.get(slot) else {
                            continue;
                        };
                        if stack.count() == 0 {
                            continue;
                        }
                        let dbg = format!("{:?}", stack);
                        let short: String = dbg.chars().take(48).collect();
                        let text = format!("槽{}: {}", slot, short);
                        event.batch.text(&text, [8.0, y], 0xFFFFFF00, false);
                        y += 10.0;
                        if y > 120.0 {
                            break;
                        }
                    }
                }
            }
        }

        event.batch.fill([MENU_X, MENU_Y, MENU_W, ROW_H - 2.0], 0xC0000000);
        let title = format!("MyClient 菜单 ({}/{})", page + 1, pc);
        event
            .batch
            .text(&title, [MENU_X + 6.0, MENU_Y + 5.0], 0xFFFFFF55, false);

        if open {
            let page_start = page * PER_PAGE;
            for i in 0..PER_PAGE {
                let idx = page_start + i;
                if idx >= TOTAL_ITEMS {
                    break;
                }
                let [x, y] = item_pos(i);
                let text = label(&state(), idx);

                let color = if idx < MOD_COUNT {
                    if on[idx] {
                        0xFF55FF55
                    } else {
                        0xFFCCCCCC
                    }
                } else if idx - MOD_COUNT == 4 && page == 0 {
                    0xFF666666
                } else if idx - MOD_COUNT == 5 && page + 1 >= pc {
                    0xFF666666
                } else {
                    0xFFCCCCCC
                };

                event.batch.fill([x, y, MENU_W, ROW_H - 2.0], 0xA0000000);
                event.batch.text(&text, [x + 4.0, y + 4.0], color, false);
            }
        }
    }

    fn render_level_stage(&self, _host: &dyn ClientHost, event: &mut RenderLevelStageEvent<'_>) {
        if !matches!(event.stage, RenderLevelStage::AfterLevel) {
            return;
        }
        let mut lines = Vec::new();
        {
            let s = state();

            if s.on[ESP] {
                for p in &s.mobs {
                    let red = s.target.is_some_and(|t| t.0 == *p);
                    let color = if red { 0xFFFF3333 } else { 0xFFFFFFFF };
                    push_box(
                        &mut lines,
                        [p[0] - 0.3, p[1], p[2] - 0.3],
                        [0.6, 1.8, 0.6],
                        color,
                    );
                }
            }

            if s.on[PLAYER_ESP] {
                for p in &s.players {
                    push_box(
                        &mut lines,
                        [p[0] - 0.3, p[1], p[2] - 0.3],
                        [0.6, 1.8, 0.6],
                        0xFF33AAFF,
                    );
                }
            }

            if s.on[BLOCKS] {
                for b in s.layers.iter().flatten().take(200) {
                    let min = [b[0] as f64, b[1] as f64, b[2] as f64];
                    push_box(&mut lines, min, [1.0, 1.0, 1.0], 0xFF33FFFF);
                }
            }
        }
        if !lines.is_empty() {
            let _ = event.draw.lines(&lines);
        }
    }

    fn render_weather(&self, _host: &mut dyn ClientHost, _e: &mut RenderWeatherEvent<'_>) -> Flow {
        if state().on[PERF] {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn tick_weather_effects(
        &self,
        _host: &mut dyn ClientHost,
        _e: &mut TickWeatherEffectsEvent<'_>,
    ) -> Flow {
        if state().on[PERF] {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn entity_shadows(&self, _host: &dyn ClientHost, _e: &mut EntityShadowsEvent) -> Flow {
        if state().on[PERF] {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn view_bobbing(&self, _host: &dyn ClientHost, event: &mut ViewBobbingEvent) {
        if state().on[PERF] {
            event.bob_view = false;
            event.strength = 0.0;
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, _e: &mut ScreenRenderPostEvent<'_>) {
        state().screen_seen = host.millis();
    }

    fn touch_input(&self, host: &mut dyn ClientHost, event: &mut TouchInputEvent) -> Flow {
        if event.cancelled || event.phase != 0 {
            return Flow::Continue;
        }
        let size = state().size;
        let p = [event.point[0] * size[0], event.point[1] * size[1]];
        if click(host, p) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn mouse_button_pre(&self, host: &mut dyn ClientHost, event: &mut MouseButtonPreEvent) -> Flow {
        if event.button != 0 || !event.pressed {
            return Flow::Continue;
        }
        let p = host.cursor();
        if click(host, p) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}