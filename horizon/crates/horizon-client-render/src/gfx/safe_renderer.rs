//! Safe graphics (unofficial Xbox port, docs/xbox/UPSTREAM-CHANGES.md in the port repository):
//! `HORIZON_SAFE_RENDERER=1` asks the device for less than the adapter offers, for a GPU that
//! loses its device on the first real frame (the Series S at the setup screen). The port's host
//! sets it from a marker in LocalState after an early device loss; anything else can set it by
//! hand. Unset, nothing changes.
//!
//! With it, `open_adapter` requests no timestamp queries (no GPU timer), no pipeline statistics,
//! count draws, texture atomics, subgroups or mappable primary buffers, and caps buffers to 1 GiB
//! and the shader-visible view heap to 500 000 views; `set_up_surface` presents with Fifo, 2 frames
//! ahead (3 buffers instead of Mailbox's 7), and offers no other present mode; HDR output stays
//! off. `HORIZON_SAFE_KEEP=timer,present,limits,features,hdr` keeps the named items as usual, so
//! a test can find which one the device needs held back.
use std::sync::OnceLock;

/// One part of safe graphics that `HORIZON_SAFE_KEEP` can leave as usual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Timestamp queries: the GPU timer and pass timing.
    Timer,
    /// Fifo with 2 frames ahead instead of Mailbox with 6.
    Present,
    /// Buffers up to 1 GiB, 500 000 views.
    Limits,
    /// Pipeline statistics, count draws, texture atomics, subgroups, mappable primary buffers.
    Features,
    /// HDR output off.
    Hdr,
}

impl Item {
    const ALL: [Item; 5] = [
        Item::Timer,
        Item::Present,
        Item::Limits,
        Item::Features,
        Item::Hdr,
    ];

    fn name(self) -> &'static str {
        match self {
            Item::Timer => "timer",
            Item::Present => "present",
            Item::Limits => "limits",
            Item::Features => "features",
            Item::Hdr => "hdr",
        }
    }
}

/// The largest buffer, and storage binding, safe graphics asks for.
pub const MAX_BUFFER: u64 = 1 << 30;
/// The most non-sampler bindings safe graphics asks for: it sizes DirectX 12's shader-visible
/// view heap (1 000 000 otherwise).
pub const MAX_VIEWS: u32 = 500_000;

struct Switches {
    on: bool,
    kept: Vec<Item>,
}

fn switches() -> &'static Switches {
    static SWITCHES: OnceLock<Switches> = OnceLock::new();
    SWITCHES.get_or_init(|| {
        let on = std::env::var("HORIZON_SAFE_RENDERER").is_ok_and(|v| switched_on(&v));
        let kept = std::env::var("HORIZON_SAFE_KEEP")
            .map(|v| kept(&v))
            .unwrap_or_default();
        Switches { on, kept }
    })
}

/// `HORIZON_SAFE_RENDERER`'s value turns it on: anything but empty, `0`, `false`, `off` or `no`.
fn switched_on(value: &str) -> bool {
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "" | "0" | "false" | "off" | "no"
    )
}

/// The items a `HORIZON_SAFE_KEEP` value names (comma- or space-separated, case ignored).
fn kept(value: &str) -> Vec<Item> {
    value
        .split([',', ' '])
        .map(|word| word.trim().to_ascii_lowercase())
        .filter_map(|word| Item::ALL.into_iter().find(|item| item.name() == word))
        .collect()
}

/// Whether safe graphics is on in this process (`HORIZON_SAFE_RENDERER`, read once).
pub fn on() -> bool {
    switches().on
}

/// Whether safe graphics holds `item` back: it is on, and `HORIZON_SAFE_KEEP` doesn't keep it.
pub fn holds(item: Item) -> bool {
    let switches = switches();
    switches.on && !switches.kept.contains(&item)
}

/// `features` without what safe graphics holds back.
pub fn features(features: wgpu::Features) -> wgpu::Features {
    trim_features(features, holds(Item::Timer), holds(Item::Features))
}

fn trim_features(mut features: wgpu::Features, timer: bool, others: bool) -> wgpu::Features {
    if timer {
        features.remove(
            wgpu::Features::TIMESTAMP_QUERY
                | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES,
        );
    }
    if others {
        features.remove(
            wgpu::Features::PIPELINE_STATISTICS_QUERY
                | wgpu::Features::MULTI_DRAW_INDIRECT_COUNT
                | wgpu::Features::TEXTURE_ATOMIC
                | wgpu::Features::SUBGROUP
                | wgpu::Features::MAPPABLE_PRIMARY_BUFFERS,
        );
    }
    features
}

/// The adapter's `limits` with the large ones capped when safe graphics holds limits back. Only
/// lowers: the texture layers the sprite arrays need and every bind-group count stay the
/// adapter's (`Limits::default()` would cut those).
pub fn limits(limits: wgpu::Limits) -> wgpu::Limits {
    if holds(Item::Limits) {
        cap_limits(limits)
    } else {
        limits
    }
}

fn cap_limits(mut limits: wgpu::Limits) -> wgpu::Limits {
    limits.max_buffer_size = limits.max_buffer_size.min(MAX_BUFFER);
    limits.max_storage_buffer_binding_size = limits
        .max_storage_buffer_binding_size
        .min(MAX_BUFFER)
        .min(limits.max_buffer_size);
    limits.max_non_sampler_bindings = limits.max_non_sampler_bindings.min(MAX_VIEWS);
    limits
}

/// Whether the swapchain presents with Fifo only.
pub fn fifo_only() -> bool {
    holds(Item::Present)
}

/// Whether HDR output stays off.
pub fn hdr_off() -> bool {
    holds(Item::Hdr)
}

/// Logs, once, that safe graphics is on and what it holds back.
pub fn log_once() {
    static LOGGED: OnceLock<()> = OnceLock::new();
    if !on() {
        return;
    }
    LOGGED.get_or_init(|| log::warn!("Horizon renderer: {}", describe()));
}

/// The log line: what safe graphics holds back, and what `HORIZON_SAFE_KEEP` keeps.
fn describe() -> String {
    let mut held = Vec::new();
    if holds(Item::Timer) {
        held.push("no GPU timer".to_owned());
    }
    if holds(Item::Features) {
        held.push("no count draws, pipeline statistics, texture atomics or subgroups".to_owned());
    }
    if holds(Item::Present) {
        held.push("Fifo with 2 frames ahead".to_owned());
    }
    if holds(Item::Hdr) {
        held.push("HDR off".to_owned());
    }
    if holds(Item::Limits) {
        held.push(format!(
            "buffers up to {} MiB, {MAX_VIEWS} views",
            MAX_BUFFER >> 20
        ));
    }
    let kept: Vec<&str> = switches().kept.iter().map(|item| item.name()).collect();
    let mut line = format!(
        "safe graphics on: {}",
        if held.is_empty() {
            "nothing held back".to_owned()
        } else {
            held.join(", ")
        }
    );
    if !kept.is_empty() {
        line.push_str(&format!(" (HORIZON_SAFE_KEEP keeps {})", kept.join(", ")));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_like_the_other_switches() {
        for on in ["1", "yes", "true", " on "] {
            assert!(switched_on(on), "{on}");
        }
        for off in ["", "0", "false", "OFF", "no"] {
            assert!(!switched_on(off), "{off}");
        }
    }

    #[test]
    fn keep_names_items_and_skips_the_rest() {
        assert_eq!(kept("timer,present"), vec![Item::Timer, Item::Present]);
        assert_eq!(kept(" Limits hdr ,bogus"), vec![Item::Limits, Item::Hdr]);
        assert!(kept("").is_empty());
    }

    #[test]
    fn features_lose_only_what_is_held_back() {
        let all = wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
            | wgpu::Features::SUBGROUP
            | wgpu::Features::INDIRECT_FIRST_INSTANCE
            | wgpu::Features::FLOAT32_FILTERABLE;
        let kept = wgpu::Features::INDIRECT_FIRST_INSTANCE | wgpu::Features::FLOAT32_FILTERABLE;
        assert_eq!(trim_features(all, true, true), kept);
        assert_eq!(trim_features(all, false, false), all);
        assert_eq!(
            trim_features(all, true, false),
            kept | wgpu::Features::SUBGROUP
        );
    }

    #[test]
    fn limits_only_come_down() {
        let big = wgpu::Limits {
            max_buffer_size: i32::MAX as u64,
            max_storage_buffer_binding_size: i32::MAX as u64 - 3,
            max_non_sampler_bindings: 1_000_000,
            max_texture_array_layers: 2048,
            ..wgpu::Limits::default()
        };
        let capped = cap_limits(big.clone());
        assert_eq!(capped.max_buffer_size, MAX_BUFFER);
        assert_eq!(capped.max_storage_buffer_binding_size, MAX_BUFFER);
        assert_eq!(capped.max_non_sampler_bindings, MAX_VIEWS);
        assert_eq!(capped.max_texture_array_layers, 2048);
        assert_eq!(capped.max_bind_groups, big.max_bind_groups);
        let small = wgpu::Limits {
            max_buffer_size: 256 << 20,
            max_storage_buffer_binding_size: 128 << 20,
            max_non_sampler_bindings: 4096,
            ..wgpu::Limits::default()
        };
        assert_eq!(cap_limits(small.clone()), small);
    }
}
