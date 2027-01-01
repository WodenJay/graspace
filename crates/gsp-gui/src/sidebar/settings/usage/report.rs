use gsp_core::{AgentKind, UsageRow};
use jiff::{ToSpan, civil::Date};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq)]
pub enum Measure {
    Tokens,
    Sessions,
    Turns,
}

impl Measure {
    pub const ALL: [Self; 3] = [Self::Tokens, Self::Sessions, Self::Turns];
    pub fn label(self) -> &'static str {
        match self {
            Self::Tokens => "Tokens",
            Self::Sessions => "Sessions",
            Self::Turns => "Turns",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Period {
    Day,
    Week,
    Month,
    Year,
}

impl Period {
    pub const ALL: [Self; 4] = [Self::Day, Self::Week, Self::Month, Self::Year];
    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
            Self::Year => "Year",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Day => "hour",
            Self::Week | Self::Month => "day",
            Self::Year => "month",
        }
    }

    pub fn start(self, date: Date) -> Date {
        match self {
            Self::Day => date,
            Self::Week => date - (date.weekday().to_monday_zero_offset() as i64).days(),
            Self::Month => date.first_of_month(),
            Self::Year => date.first_of_year(),
        }
    }

    pub fn shift(self, date: Date, steps: i64) -> Date {
        self.start(date).saturating_add(match self {
            Self::Day => steps.days(),
            Self::Week => steps.weeks(),
            Self::Month => steps.months(),
            Self::Year => steps.years(),
        })
    }

    pub fn title(self, start: Date) -> String {
        match self {
            Self::Day => start.strftime("%-d %b %Y").to_string(),
            Self::Week => format!(
                "{} – {}",
                start.strftime("%-d %b"),
                (start + 6.days()).strftime("%-d %b %Y")
            ),
            Self::Month => start.strftime("%B %Y").to_string(),
            Self::Year => start.year().to_string(),
        }
    }

    pub fn tick(self, start: Date, i: usize) -> String {
        match self {
            Self::Day => format!("{i:02}:00"),
            Self::Week | Self::Month => (start + (i as i64).days()).strftime("%-d %b").to_string(),
            Self::Year => (start + (i as i64).months()).strftime("%b").to_string(),
        }
    }
}

pub struct Report<'a> {
    pub start: Date,
    pub end: Date,
    pub totals: [u64; 3],
    pub cost: Option<f64>,
    pub bars: Vec<u64>,
    pub days: BTreeMap<Date, u64>,
    pub workspaces: BTreeMap<Option<u64>, u64>,
    pub models: BTreeMap<&'a str, u64>,
    pub model_costs: BTreeMap<&'a str, f64>,
}

impl<'a> Report<'a> {
    pub fn new(
        rows: &'a [UsageRow],
        agent: Option<AgentKind>,
        date: Date,
        period: Period,
        measure: Measure,
    ) -> Self {
        let start = period.start(date);
        let end = period.shift(start, 1);
        let count = match period {
            Period::Day => 24,
            Period::Week => 7,
            Period::Month => start.days_in_month() as usize,
            Period::Year => 12,
        };
        let mut result = Self {
            start,
            end,
            totals: [0; 3],
            cost: None,
            bars: vec![0; count],
            days: BTreeMap::new(),
            workspaces: BTreeMap::new(),
            models: BTreeMap::new(),
            model_costs: BTreeMap::new(),
        };
        for row in rows
            .iter()
            .filter(|row| agent.is_none_or(|kind| row.kind == kind))
        {
            let (year, month, day) = row.date;
            let Ok(date) = Date::new(year, month, day) else {
                continue;
            };
            let values = [row.tokens, row.sessions, row.turns];
            let n = values[measure as usize];
            if n > 0 {
                add(&mut result.days, date, n);
            }
            if date < start || date >= end {
                continue;
            }
            for (total, value) in result.totals.iter_mut().zip(values) {
                *total = total.saturating_add(value);
            }
            if let Some(cost) = row.cost {
                *result.cost.get_or_insert(0.) += cost;
                *result.model_costs.entry(&row.model).or_default() += cost;
            }
            if n == 0 {
                continue;
            }
            let i = match period {
                Period::Day => row.hour as usize,
                Period::Week => date.weekday().to_monday_zero_offset() as usize,
                Period::Month => day as usize - 1,
                Period::Year => month as usize - 1,
            };
            result.bars[i] = result.bars[i].saturating_add(n);
            add(&mut result.workspaces, row.workspace, n);
            add(&mut result.models, row.model.as_str(), n);
        }
        result
    }
}

fn add<K: Ord>(map: &mut BTreeMap<K, u64>, key: K, n: u64) {
    let value = map.entry(key).or_default();
    *value = value.saturating_add(n);
}
