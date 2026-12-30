use std::path::PathBuf;

use bmir_core::{
    Chart, ChartPass, DropMines, KeyCount, Lane, Mirror, PassExtensionPolicy, PassOptions,
    RemapLanes, ShiftTime,
};
use clap::Args;

use crate::app::{EXIT_CHART_FAILURE, EXIT_USAGE, Failed, Written};
use crate::diagnostics::cli_error;
use crate::import::write_chart;
use crate::input::load_chart;

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools)] // Independent command-line flags.
pub(crate) struct TransformArguments {
    /// Input .bmir, .bmdsl, .osu, or .qua file.
    input: PathBuf,
    /// New .bmir file; it must be in the input directory if the chart has assets.
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: PathBuf,
    /// Remove every mine. Transforms run in the order listed here.
    #[arg(long)]
    drop_mines: bool,
    /// Flip the lanes horizontally.
    #[arg(long)]
    mirror: bool,
    /// New lane for each source lane, for example 3,2,1,0.
    #[arg(long, value_delimiter = ',', value_name = "LANES")]
    remap: Option<Vec<u32>>,
    /// Key count after --remap; defaults to the current key count.
    #[arg(long, requires = "remap")]
    keys: Option<u32>,
    /// Move every time by this many microseconds.
    #[arg(long, value_name = "MICROSECONDS", allow_hyphen_values = true)]
    shift_us: Option<i64>,
    /// Remove extensions; without this, transforming a chart with extensions fails.
    #[arg(long)]
    drop_extensions: bool,
    /// Emit the versioned diagnostics document as JSON.
    #[arg(long)]
    pub json: bool,
}

impl TransformArguments {
    fn passes(&self, chart: &Chart) -> Result<Vec<Box<dyn ChartPass>>, Failed> {
        let mut passes: Vec<Box<dyn ChartPass>> = Vec::new();
        if self.drop_mines {
            passes.push(Box::new(DropMines));
        }
        if self.mirror {
            passes.push(Box::new(Mirror));
        }
        if let Some(lanes) = &self.remap {
            let keys = self.keys.unwrap_or(chart.key_count.get());
            let Some(keys) = KeyCount::new(keys) else {
                return Err(usage("--keys must be greater than zero"));
            };
            passes.push(Box::new(RemapLanes::new(
                keys,
                lanes.iter().copied().map(Lane).collect(),
            )));
        }
        if let Some(delta) = self.shift_us {
            passes.push(Box::new(ShiftTime { delta }));
        }
        if passes.is_empty() {
            return Err(usage("choose at least one transform"));
        }
        Ok(passes)
    }
}

fn usage(message: &str) -> Failed {
    Failed {
        code: EXIT_USAGE,
        diagnostics: vec![cli_error("E_CLI_TRANSFORM", message)],
    }
}

pub(crate) fn run(arguments: &TransformArguments) -> Result<Written, Failed> {
    let loaded = load_chart(&arguments.input, &mut std::io::empty(), false, false)?;
    let passes = arguments.passes(&loaded.chart)?;
    let options = PassOptions {
        extensions: if arguments.drop_extensions {
            PassExtensionPolicy::DropAll
        } else {
            PassExtensionPolicy::RejectNonEmpty
        },
    };
    let mut chart = loaded.chart;
    let mut diagnostics = loaded.diagnostics;
    for pass in passes {
        let output = pass.apply(&chart, &options).map_err(|failure| Failed {
            code: EXIT_CHART_FAILURE,
            diagnostics: failure.diagnostics,
        })?;
        chart = output.chart;
        diagnostics.extend(output.diagnostics);
    }
    write_chart(&chart, &arguments.input, &arguments.output)?;
    Ok(Written {
        message: format!("transformed {}", arguments.output.display()),
        diagnostics,
    })
}
