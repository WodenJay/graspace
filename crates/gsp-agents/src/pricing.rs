/// Disjoint counts for one response. Cache writes are split by lifetime;
/// the provider's default lifetime applies when only a total is recorded.
pub(crate) struct Tokens {
    pub input: u64,
    pub output: u64,
    pub read: u64,
    pub write: u64,
    pub long_write: u64,
}

impl Tokens {
    // Standard API prices, USD per million tokens, checked 2027-01-01.
    // https://developers.openai.com/api/docs/pricing
    fn openai(&self, model: &str) -> Option<Rates> {
        let (input, read, output, tiered, writes) = match model {
            "gpt-6.3-astra" | "gpt-6.2-astra" => (8., 0.40, 40., true, true),
            "gpt-6.2-sol" | "gpt-6.1-sol" => (2., 0.10, 10., true, true),
            "gpt-6.1-terra" => (1., 0.05, 5., true, true),
            "gpt-6-luna" => (0.10, 0.01, 0.50, true, true),
            "gpt-6-astra" => (10., 1., 50., true, true),
            "gpt-6-sol" => (2., 0.20, 10., true, true),
            "gpt-5.6-sol" => (5., 0.50, 30., true, true),
            "gpt-5.6-terra" => (2., 0.20, 12., true, true),
            "gpt-5.6-luna" => (0.20, 0.02, 1.20, true, true),
            "gpt-5.5" | "gpt-5.5-2026-04-23" => (5., 0.50, 30., true, false),
            "gpt-5.4" | "gpt-5.4-2026-03-05" => (2.5, 0.25, 15., true, false),
            "gpt-5.5-pro" | "gpt-5.4-pro" if self.read == 0 => (30., 0., 180., true, false),
            "gpt-5.4-mini" | "gpt-5.4-mini-2026-03-17" => (0.75, 0.075, 4.5, false, false),
            "gpt-5.3-codex" | "gpt-5.2-codex" | "gpt-5.2" | "gpt-5.2-2025-12-11" => {
                (1.75, 0.175, 14., false, false)
            }
            "gpt-5.1-codex-mini" => (0.25, 0.025, 2., false, false),
            "gpt-5.1-codex-max" | "gpt-5.1-codex" | "gpt-5-codex" | "gpt-5"
            | "gpt-5-2025-08-07" | "gpt-5.1" | "gpt-5.1-2025-11-13" => {
                (1.25, 0.125, 10., false, false)
            }
            "codex-mini-latest" => (1.5, 0.375, 6., false, false),
            _ => return None,
        };
        let long = tiered && self.prompt() > 272_000;
        let input = if long { input * 2. } else { input };
        Some(Rates {
            input,
            read: if long { read * 2. } else { read },
            output: if long { output * 1.5 } else { output },
            write: if writes { input * 1.25 } else { input },
            long_write: if writes { input * 2.5 } else { input },
        })
    }

    fn prompt(&self) -> u64 {
        self.input
            .saturating_add(self.read)
            .saturating_add(self.write)
            .saturating_add(self.long_write)
    }

    pub fn total(&self) -> u64 {
        self.prompt().saturating_add(self.output)
    }

    pub fn cost(&self, model: Option<&str>) -> Option<f64> {
        let model = model?;
        let rates = anthropic(model, self.prompt()).or_else(|| self.openai(model))?;
        Some(
            (self.input as f64 * rates.input
                + self.output as f64 * rates.output
                + self.read as f64 * rates.read
                + self.write as f64 * rates.write
                + self.long_write as f64 * rates.long_write)
                / 1_000_000.,
        )
    }
}

struct Rates {
    input: f64,
    output: f64,
    read: f64,
    write: f64,
    long_write: f64,
}

// Standard USD per million tokens, checked 2027-01-01.
// https://platform.claude.com/docs/en/about-claude/pricing
fn anthropic(model: &str, prompt: u64) -> Option<Rates> {
    let (input, read, output) = match model {
        "claude-opus-5-6" | "claude-opus-5-5" => (4., 0.20, 20.),
        "claude-opus-5"
        | "claude-opus-4-8"
        | "claude-opus-4-7"
        | "claude-opus-4-6"
        | "claude-opus-4-5"
        | "claude-opus-4-5-20251101" => (5., 0.50, 25.),
        "claude-opus-4-1-20250805" | "claude-opus-4-20250514" => (15., 1.50, 75.),
        "claude-sonnet-5-6" | "claude-sonnet-5-5" => (2., 0.10, 10.),
        "claude-sonnet-5" => (2., 0.20, 10.),
        "claude-sonnet-4-6"
        | "claude-sonnet-4-5"
        | "claude-sonnet-4-5-20250929"
        | "claude-sonnet-4-20250514" => (3., 0.30, 15.),
        "claude-haiku-4-5" | "claude-haiku-4-5-20251001" => (1., 0.10, 5.),
        "claude-haiku-5-5" if prompt <= 100_000 => (0.10, 0.01, 0.50),
        "claude-haiku-5-5" => (0.50, 0.05, 2.50),
        "claude-fable-5-2" | "claude-mythos-5-2" => (8., 0.20, 40.),
        "claude-fable-5-1" | "claude-mythos-5-1" => (10., 0.25, 50.),
        "claude-fable-5" | "claude-mythos-5" => (10., 1., 50.),
        _ => return None,
    };
    Some(Rates {
        input,
        output,
        read,
        write: input * 1.25,
        long_write: input * 2.,
    })
}
