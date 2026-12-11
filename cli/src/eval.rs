use crate::{
    customize::CustomizeMode,
    global::GlobalContext,
    input::{InputOptions, StdinFormat},
};

#[derive(clap::Parser, Debug)]
pub struct EvalCommand {
    /// Evaluate each input file independently instead of merging them into a single record.
    #[arg(long)]
    pub no_merge: bool,

    #[command(flatten)]
    pub input: InputOptions<CustomizeMode, StdinFormat>,
}

impl EvalCommand {
    pub fn run(self, ctxt: &mut GlobalContext) {
        if self.no_merge && self.input.files.len() > 1 {
            for options in self.input.split_per_file() {
                ctxt.with_program(&options, |program| {
                    program.eval_full().map(|t| println!("{t}"))
                });
            }
        } else {
            ctxt.with_program(&self.input, |program| {
                program.eval_full().map(|t| println!("{t}"))
            });
        }
    }
}
