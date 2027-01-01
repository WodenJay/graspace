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
        let rates = anthropic(model?, self.prompt())?;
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
