use std::{fs, path::PathBuf};

use nickel_lang_core::{
    error::{Error, IOError},
    eval::{cache::CacheImpl, value::NickelValue},
    files::Files,
    program::Program,
    serialize::{self, ExportFormat, ExportOptions, YamlVersion},
};

use crate::{
    customize::CustomizeMode,
    error::{CliUsageError, Error as CliError},
    global::GlobalContext,
    input::{InputOptions, StdinFormat},
};

#[derive(clap::Parser, Debug)]
pub struct ExportCommand {
    #[arg(long, short, value_enum, default_value_t)]
    pub format: ExportFormat,

    /// The YAML version to target. `compat` (the default) quotes strings
    /// matching YAML 1.1 numeric, boolean (yes/no/on/off/y/n), null, timestamp,
    /// and reserved-token spellings to preserve their type across readers.
    /// `1.2` only quotes what YAML 1.2 requires.
    #[arg(long, value_enum)]
    pub yaml_version: Option<YamlVersion>,

    /// Output file. Standard output by default
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    #[command(flatten)]
    pub input: InputOptions<CustomizeMode, StdinFormat>,
}

impl ExportCommand {
    pub fn run(self, ctxt: &mut GlobalContext) {
        if self.yaml_version.is_some()
            && !matches!(
                self.format,
                ExportFormat::Yaml | ExportFormat::YamlDocuments
            )
        {
            ctxt.reporter
                .report_result::<(), _>(Err(CliError::CliUsage {
                    files: Files::empty(),
                    error: CliUsageError::YamlVersionWithoutYaml {
                        format: self.format,
                    },
                }));
            return;
        }

        ctxt.with_program(&self.input, |program| self.export(program));
    }

    fn options(&self) -> ExportOptions {
        ExportOptions {
            yaml_version: self.yaml_version.unwrap_or_default(),
        }
    }

    fn export(&self, program: &mut Program<CacheImpl>) -> Result<(), Error> {
        let rt = program.eval_full_for_export()?;

        serialize::validate(self.format, &rt)
            .map_err(|error| error.with_pos_table(program.pos_table().clone()))?;

        if let Some(file) = &self.output {
            let out = std::io::BufWriter::new(fs::File::create(file).map_err(IOError::from)?);
            self.export_to(program, &rt, out)?;
        } else {
            let out = std::io::BufWriter::new(std::io::stdout().lock());
            self.export_to(program, &rt, out)?;
        }

        Ok(())
    }

    fn export_to(
        &self,
        program: &mut Program<CacheImpl>,
        value: &NickelValue,
        mut out: impl std::io::Write,
    ) -> Result<(), Error> {
        // We only add a trailing newline for JSON exports. Both YAML and TOML
        // exporters already append a trailing newline by default.
        let trailing_newline = self.format == ExportFormat::Json;

        serialize::to_writer_with_options(&mut out, self.format, value, self.options())
            .map_err(|error| error.with_pos_table(program.pos_table().clone()))?;

        if trailing_newline {
            writeln!(out).map_err(IOError::from)?;
        }
        out.flush().map_err(IOError::from)?;
        Ok(())
    }
}
