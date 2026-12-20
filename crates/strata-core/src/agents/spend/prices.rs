//! What one API response costs, for agents whose cost strata works out
//! itself: terminal agents, read from their transcripts. (Hosted agents'
//! costs come from the Agent SDK, which prices them with its own table.)
//!
//! **Updating.** Every number here is from Anthropic's pricing page,
//! <https://platform.claude.com/docs/en/about-claude/pricing>, as read on
//! 2026-12-19: the "Model pricing" table (US dollars per million tokens),
//! "Fast mode pricing", "Long context pricing" (Claude Haiku 5.5 over 100,000
//! prompt tokens), "Data residency pricing" (1.1x for `inference_geo: "us"`)
//! and the web search tool ($10 per 1,000 searches). Model ids are the
//! Claude API ids from the models overview,
//! <https://platform.claude.com/docs/en/about-claude/models/overview>.
//! When prices change or a model is added, edit [`PRICES`] and the date
//! above; a model missing from the table is counted in tokens and costs
//! nothing (the daemon logs it once).

/// Dollars per million tokens of each kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    pub input: f64,
    /// Writing to the 5-minute prompt cache.
    pub cache_write_5m: f64,
    /// Writing to the 1-hour prompt cache.
    pub cache_write_1h: f64,
    /// Cache hits and refreshes.
    pub cache_read: f64,
    pub output: f64,
}

/// One model's prices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPrice {
    /// The Claude API id; dated ids (`-20251101`) and provider prefixes
    /// (`anthropic.`) match it too.
    pub id: &'static str,
    pub rates: Rates,
    /// Fast mode's input and output prices. Cache prices keep their
    /// multipliers of the input price on top ("Prompt caching multipliers
    /// ... apply on top of fast mode prices").
    pub fast: Option<(f64, f64)>,
    /// Higher prices for a request whose prompt (input, cache reads and
    /// cache writes together) is over this many tokens.
    pub long_context: Option<(u64, Rates)>,
}

const fn rates(input: f64, w5m: f64, w1h: f64, read: f64, output: f64) -> Rates {
    Rates {
        input,
        cache_write_5m: w5m,
        cache_write_1h: w1h,
        cache_read: read,
        output,
    }
}

const fn model(id: &'static str, rates: Rates) -> ModelPrice {
    ModelPrice {
        id,
        rates,
        fast: None,
        long_context: None,
    }
}

const fn fast(mut price: ModelPrice, input: f64, output: f64) -> ModelPrice {
    price.fast = Some((input, output));
    price
}

/// The price table. Columns as on the pricing page: base input, 5m cache
/// writes, 1h cache writes, cache hits and refreshes, output.
#[rustfmt::skip]
pub const PRICES: &[ModelPrice] = &[
    fast(model("claude-fable-5-2",  rates(8.0, 10.0, 16.0, 0.20, 40.0)), 16.0, 80.0),
    fast(model("claude-mythos-5-2", rates(8.0, 10.0, 16.0, 0.20, 40.0)), 16.0, 80.0),
    model("claude-fable-5-1",       rates(10.0, 12.50, 20.0, 0.25, 50.0)),
    model("claude-mythos-5-1",      rates(10.0, 12.50, 20.0, 0.25, 50.0)),
    model("claude-fable-5",         rates(10.0, 12.50, 20.0, 1.0, 50.0)),
    model("claude-mythos-5",        rates(10.0, 12.50, 20.0, 1.0, 50.0)),
    fast(model("claude-opus-5-5",   rates(4.0, 5.0, 8.0, 0.20, 20.0)), 8.0, 40.0),
    fast(model("claude-opus-5",     rates(5.0, 6.25, 10.0, 0.50, 25.0)), 10.0, 50.0),
    model("claude-opus-4-8",        rates(5.0, 6.25, 10.0, 0.50, 25.0)),
    model("claude-opus-4-7",        rates(5.0, 6.25, 10.0, 0.50, 25.0)),
    model("claude-opus-4-6",        rates(5.0, 6.25, 10.0, 0.50, 25.0)),
    model("claude-opus-4-5",        rates(5.0, 6.25, 10.0, 0.50, 25.0)),
    model("claude-opus-4-1",        rates(15.0, 18.75, 30.0, 1.50, 75.0)),
    model("claude-opus-4",          rates(15.0, 18.75, 30.0, 1.50, 75.0)),
    model("claude-sonnet-5-5",      rates(2.0, 2.50, 4.0, 0.10, 10.0)),
    model("claude-sonnet-5",        rates(2.0, 2.50, 4.0, 0.20, 10.0)),
    model("claude-sonnet-4-6",      rates(3.0, 3.75, 6.0, 0.30, 15.0)),
    model("claude-sonnet-4-5",      rates(3.0, 3.75, 6.0, 0.30, 15.0)),
    model("claude-sonnet-4",        rates(3.0, 3.75, 6.0, 0.30, 15.0)),
    ModelPrice {
        long_context: Some((100_000, rates(0.50, 0.625, 1.0, 0.05, 2.50))),
        ..model("claude-haiku-5-5", rates(0.10, 0.125, 0.20, 0.01, 0.50))
    },
    model("claude-haiku-4-5",       rates(1.0, 1.25, 2.0, 0.10, 5.0)),
];

/// Data residency: `inference_geo: "us"` multiplies every token price.
pub const US_INFERENCE_MULTIPLIER: f64 = 1.1;
/// Web search, per search.
pub const WEB_SEARCH_USD: f64 = 10.0 / 1000.0;

/// The prices for a model id as Claude Code records it (`claude-opus-5-5`,
/// `claude-opus-4-5-20251101`, `anthropic.claude-sonnet-5-5`), or `None`
/// for a model not in the table.
pub fn lookup(model: &str) -> Option<&'static ModelPrice> {
    let start = model.find("claude-")?;
    let model = &model[start..];
    PRICES
        .iter()
        .filter(|p| model.strip_prefix(p.id).is_some_and(is_suffix))
        .max_by_key(|p| p.id.len())
}

/// What may follow a model id and still be that model: nothing, a date
/// (`-20251101`, `@20251101`, maybe followed by more, as Bedrock's
/// `-v1:0`), or a bracketed note (`[1m]`). Anything else is another model:
/// `claude-opus-4-9` is not `claude-opus-4`.
fn is_suffix(rest: &str) -> bool {
    if rest.is_empty() || rest.starts_with('[') {
        return true;
    }
    let Some(date) = rest.strip_prefix('-').or_else(|| rest.strip_prefix('@')) else {
        return false;
    };
    date.len() >= 8 && date.as_bytes()[..8].iter().all(u8::is_ascii_digit)
}

/// The tokens of one API response, as its `usage` reports them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    /// All cache writes; `cache_write_1h` of them went to the 1-hour cache,
    /// the rest to the 5-minute one.
    pub cache_write: u64,
    pub cache_write_1h: u64,
    pub web_searches: u64,
    /// `usage.speed` was `fast`.
    pub fast: bool,
    /// `usage.inference_geo` was `us`.
    pub us_only: bool,
}

impl Usage {
    /// An API response's `usage` object, as transcripts and the Agent SDK's
    /// assistant messages carry it. Missing counts are zero.
    pub fn from_json(usage: &serde_json::Value) -> Self {
        use serde_json::Value;
        let at = |path: &[&str]| {
            path.iter()
                .try_fold(usage, |v, k| v.get(k))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        Usage {
            input: at(&["input_tokens"]),
            output: at(&["output_tokens"]),
            cache_read: at(&["cache_read_input_tokens"]),
            cache_write: at(&["cache_creation_input_tokens"]),
            // Without the split, every write is priced as a 5-minute one.
            cache_write_1h: at(&["cache_creation", "ephemeral_1h_input_tokens"]),
            web_searches: at(&["server_tool_use", "web_search_requests"]),
            fast: usage.get("speed").and_then(Value::as_str) == Some("fast"),
            us_only: usage.get("inference_geo").and_then(Value::as_str) == Some("us"),
        }
    }
}

/// What `usage` cost on `price`'s model, in US dollars.
pub fn cost(price: &ModelPrice, usage: &Usage) -> f64 {
    let prompt = usage.input + usage.cache_read + usage.cache_write;
    let mut r = match price.long_context {
        Some((threshold, long)) if prompt > threshold => long,
        _ => price.rates,
    };
    if usage.fast {
        if let Some((input, output)) = price.fast {
            // Cache prices are multiples of the input price.
            let scale = input / r.input;
            r = Rates {
                input,
                cache_write_5m: r.cache_write_5m * scale,
                cache_write_1h: r.cache_write_1h * scale,
                cache_read: r.cache_read * scale,
                output,
            };
        }
    }
    let write_1h = usage.cache_write_1h.min(usage.cache_write);
    let write_5m = usage.cache_write - write_1h;
    let tokens = usage.input as f64 * r.input
        + write_5m as f64 * r.cache_write_5m
        + write_1h as f64 * r.cache_write_1h
        + usage.cache_read as f64 * r.cache_read
        + usage.output as f64 * r.output;
    let geo = if usage.us_only {
        US_INFERENCE_MULTIPLIER
    } else {
        1.0
    };
    tokens / 1_000_000.0 * geo + usage.web_searches as f64 * WEB_SEARCH_USD
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn model_ids_match_their_own_prices_only() {
        let id = |m: &str| lookup(m).map(|p| p.id);
        assert_eq!(id("claude-opus-5-5"), Some("claude-opus-5-5"));
        assert_eq!(id("claude-opus-5"), Some("claude-opus-5"));
        assert_eq!(id("claude-opus-4-5-20251101"), Some("claude-opus-4-5"));
        assert_eq!(id("claude-opus-4-20250514"), Some("claude-opus-4"));
        assert_eq!(id("anthropic.claude-sonnet-5-5"), Some("claude-sonnet-5-5"));
        assert_eq!(
            id("us.anthropic.claude-haiku-4-5-20251001-v1:0"),
            Some("claude-haiku-4-5")
        );
        assert_eq!(id("claude-opus-4-1@20250805"), Some("claude-opus-4-1"));
        assert_eq!(id("claude-opus-5-5[1m]"), Some("claude-opus-5-5"));
        // A model the table does not know is not priced as a neighbour.
        assert_eq!(id("claude-opus-4-9"), None);
        assert_eq!(id("claude-opus-5-55"), None);
        assert_eq!(id("<synthetic>"), None);
        assert_eq!(id("gpt-5"), None);
    }

    #[test]
    fn ids_are_unique() {
        let mut ids: Vec<&str> = PRICES.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PRICES.len());
    }

    #[test]
    fn cache_prices_follow_the_documented_multipliers() {
        // 5m writes are 1.25x the input price and 1h writes 2x, for every
        // model: a typo in the table shows up here.
        for p in PRICES {
            let mut all = vec![p.rates];
            all.extend(p.long_context.map(|(_, r)| r));
            for r in all {
                assert!(close(r.cache_write_5m, r.input * 1.25), "{}", p.id);
                assert!(close(r.cache_write_1h, r.input * 2.0), "{}", p.id);
                assert!(r.cache_read < r.input && r.output > r.input, "{}", p.id);
            }
        }
    }

    #[test]
    fn a_response_is_priced_by_kind_of_token() {
        let opus = lookup("claude-opus-5-5").unwrap();
        let usage = Usage {
            input: 1_000_000,
            output: 1_000_000,
            cache_read: 1_000_000,
            cache_write: 2_000_000,
            cache_write_1h: 1_000_000,
            ..Usage::default()
        };
        // 4 + 20 + 0.20 + 5 (5m) + 8 (1h)
        assert!(close(cost(opus, &usage), 37.2));
        // The pricing page's worked example: 10,000 uncached input, 40,000
        // cache reads and 15,000 output tokens on Opus 5.5 (session runtime
        // aside).
        let example = Usage {
            input: 10_000,
            cache_read: 40_000,
            output: 15_000,
            ..Usage::default()
        };
        assert!(close(cost(opus, &example), 0.348));
    }

    #[test]
    fn modifiers() {
        let opus = lookup("claude-opus-5-5").unwrap();
        let base = Usage {
            input: 1_000_000,
            output: 1_000_000,
            ..Usage::default()
        };
        assert!(close(cost(opus, &base), 24.0));
        let us = Usage {
            us_only: true,
            ..base
        };
        assert!(close(cost(opus, &us), 26.4));
        let fast = Usage {
            fast: true,
            cache_read: 1_000_000,
            ..base
        };
        // 8 + 40, and cache reads at 0.05x the fast input price.
        assert!(close(cost(opus, &fast), 48.4));
        let search = Usage {
            web_searches: 3,
            ..Usage::default()
        };
        assert!(close(cost(opus, &search), 0.03));

        // Haiku 5.5 charges more above 100,000 prompt tokens, counting
        // cache reads and writes as prompt.
        let haiku = lookup("claude-haiku-5-5").unwrap();
        let short = Usage {
            input: 50_000,
            cache_read: 50_000,
            ..Usage::default()
        };
        assert!(close(cost(haiku, &short), 0.005 + 0.0005));
        let long = Usage {
            input: 50_000,
            cache_read: 50_001,
            ..Usage::default()
        };
        assert!(close(cost(haiku, &long), 0.025 + 50_001.0 * 0.05 / 1e6));
    }
}
