use super::Record;
use crate::cli::{BenchmarkArgs, Provider};
use crate::error::Result;
use crate::memory::context::Context;
use crate::output::Out;
use memoire_api::memory::MAX_RECALL_LIMIT;
use memoire_memory::model::Status;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize)]
struct Row {
    event: &'static str,
    added: usize,
    cumulative: usize,
    retained: usize,
    no_dedup: usize,
    leads: usize,
    read: usize,
    with_reads_retained: usize,
    missing_read: bool,
    snapshot: usize,
    available: Option<bool>,
    no_dedup_available: Option<bool>,
    no_dedup_leads: usize,
}

#[derive(Default, Serialize)]
struct Summary {
    hook: usize,
    peak: usize,
    no_dedup: usize,
    with_reads: usize,
    peak_with_reads: usize,
    reads: usize,
    missing_reads: usize,
    eager: usize,
    quiet: usize,
    leads: usize,
    no_dedup_leads: usize,
    distinct: usize,
    no_dedup_distinct: usize,
    shared_distinct: usize,
    hits: usize,
    no_dedup_hits: usize,
    checks: usize,
}

#[derive(Default)]
struct Coverage {
    visible: HashMap<String, Status>,
    distinct: HashSet<(String, &'static str)>,
}

impl Coverage {
    fn observe(&mut self, context: Context, target: &Option<(String, Status)>) -> Option<bool> {
        for (id, status) in context.emitted {
            self.distinct.insert((id.clone(), status.as_str()));
            self.visible.insert(id, status);
        }
        target
            .as_ref()
            .map(|(id, status)| self.visible.get(id) == Some(status))
    }
}

#[derive(Serialize)]
pub(super) struct Report {
    provider: Provider,
    source: &'static str,
    unit: &'static str,
    records: usize,
    snapshot_capped: bool,
    summary: Summary,
    events: Vec<Row>,
    #[serde(skip)]
    current: Coverage,
    #[serde(skip)]
    repeated: Coverage,
}

impl Report {
    pub fn new(args: &BenchmarkArgs, records: usize) -> Self {
        Self {
            provider: args.provider,
            source: if args.live { "live" } else { "fixture" },
            unit: if args.tokens {
                "o200k_base tokens"
            } else {
                "characters"
            },
            records,
            snapshot_capped: args.live && records >= MAX_RECALL_LIMIT as usize,
            summary: Summary::default(),
            events: Vec::new(),
            current: Coverage::default(),
            repeated: Coverage::default(),
        }
    }

    pub fn record(
        &mut self,
        event: &'static str,
        current: Context,
        repeated: Context,
        target: Option<(String, Status)>,
        records: &[Record],
        count: impl Fn(&str) -> usize,
    ) {
        let projected = |r: &Record| count(&format!("{}\n{}", r.lead.title, r.body));
        let reset = matches!(event, "start" | "compact" | "silent");
        let (retained, with_reads_retained, snapshot) = if reset {
            self.current.visible.clear();
            self.repeated.visible.clear();
            (0, 0, records.iter().map(projected).sum())
        } else {
            let last = self.events.last().expect("the session begins with start");
            (last.retained, last.with_reads_retained, 0)
        };
        let first = current
            .emitted
            .first()
            .and_then(|(id, _)| records.iter().find(|r| r.lead.id == *id));
        let read = first.map_or(0, projected);
        let added = count(&current.text);
        let s = &mut self.summary;
        let row = Row {
            event,
            added,
            cumulative: s.hook + added,
            retained: retained + added,
            no_dedup: count(&repeated.text),
            leads: current.emitted.len(),
            no_dedup_leads: repeated.emitted.len(),
            read,
            with_reads_retained: with_reads_retained + added + read,
            missing_read: !current.emitted.is_empty() && first.is_none(),
            snapshot,
            available: self.current.observe(current, &target),
            no_dedup_available: self.repeated.observe(repeated, &target),
        };
        s.hook = row.cumulative;
        s.peak = s.peak.max(row.retained);
        s.no_dedup += row.no_dedup;
        s.with_reads += added + read;
        s.peak_with_reads = s.peak_with_reads.max(row.with_reads_retained);
        s.reads += usize::from(read > 0);
        s.missing_reads += usize::from(row.missing_read);
        s.eager += snapshot;
        s.quiet += usize::from(added == 0);
        s.leads += row.leads;
        s.no_dedup_leads += row.no_dedup_leads;
        s.checks += usize::from(target.is_some());
        s.hits += usize::from(row.available == Some(true));
        s.no_dedup_hits += usize::from(row.no_dedup_available == Some(true));
        self.events.push(row);
    }

    pub fn print(mut self, out: &Out) -> Result<()> {
        let s = &mut self.summary;
        s.distinct = self.current.distinct.len();
        s.no_dedup_distinct = self.repeated.distinct.len();
        s.shared_distinct = self
            .current
            .distinct
            .intersection(&self.repeated.distinct)
            .count();
        if out.json {
            return out.json(&self);
        }
        out.line(&format!(
            "{:?} · {} · {} · {} snapshot records",
            self.provider, self.source, self.unit, self.records
        ))?;
        out.line(" # event          added    total   window  no-dedup    read   upfront  target")?;
        for (i, row) in self.events.iter().enumerate() {
            let availability = match row.available {
                None => "-",
                Some(true) => "hit",
                Some(false) => "miss",
            };
            out.line(&format!(
                "{i:2} {:13} {:6} {:8} {:8} {:9} {:7} {:9}  {availability}",
                row.event,
                row.added,
                row.cumulative,
                row.retained,
                row.no_dedup,
                row.read,
                row.snapshot
            ))?;
        }
        out.line(&format!(
            "Hook {} total, {} peak. Without deduplication {} total.",
            s.hook, s.peak, s.no_dedup
        ))?;
        if s.no_dedup > 0 {
            let difference = s.hook.abs_diff(s.no_dedup);
            let direction = if s.hook <= s.no_dedup {
                "fewer"
            } else {
                "more"
            };
            out.line(&format!(
                "Deduplication used {difference} {direction} {} ({:.1}%).",
                self.unit,
                100.0 * difference as f64 / s.no_dedup as f64
            ))?;
        }
        out.line(&format!(
            "With first-lead reads {} total, {} peak. Upfront each window {} total.",
            s.with_reads, s.peak_with_reads, s.eager
        ))?;
        out.line(&format!(
            "Leads {} vs {} without deduplication. Distinct ID/status pairs {} vs {}, {} shared.",
            s.leads, s.no_dedup_leads, s.distinct, s.no_dedup_distinct, s.shared_distinct
        ))?;
        if s.checks > 0 {
            out.line(&format!(
                "Targets available {}/{} vs {}/{} without deduplication.",
                s.hits, s.checks, s.no_dedup_hits, s.checks
            ))?;
        }
        if self.snapshot_capped {
            out.note(&format!("Partial projection. The upfront and read estimates use only the first {MAX_RECALL_LIMIT} records."));
        }
        if s.missing_reads > 0 {
            out.note(&format!(
                "Partial projection. {} first leads were outside the snapshot. Their read costs are excluded.",
                s.missing_reads
            ));
        }
        Ok(())
    }
}
