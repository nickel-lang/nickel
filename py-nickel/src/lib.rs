use std::ffi::OsString;

use nickel_lang_core::{
    error::{
        Error, PointedExportErrorData,
        report::{ColorOpt, report_as_str},
    },
    eval::{cache::CacheImpl, value::NickelValue},
    files::Files,
    program::{Program, ProgramBuilder},
    repl::{EvalResult, Repl, ReplImpl},
    serialize,
};

use pyo3::{
    PyErr, PyResult, create_exception, exceptions::PyException, pyclass, pyfunction, pymethods,
    pymodule,
};

create_exception!(nickel, NickelException, PyException);

fn make_py_exception(mut files: Files, err: impl Into<Error>) -> PyErr {
    NickelException::new_err(report_as_str(&mut files, err.into(), ColorOpt::Never))
}

fn to_json_str(term: NickelValue) -> Result<String, PointedExportErrorData> {
    serialize::validate(serialize::ExportFormat::Json, &term)?;
    serialize::to_string(serialize::ExportFormat::Json, &term)
}

/// Python wrapper for a REPL instance.
#[pyclass(unsendable)]
pub struct Context {
    inner: ReplImpl<CacheImpl>,
}

impl Context {
    fn bail(&mut self, e: impl Into<Error>) -> PyErr {
        make_py_exception(self.inner.cache_mut().sources.files().clone(), e)
    }
}

#[pymethods]
impl Context {
    #[new]
    #[pyo3(signature=(import_paths = None))]
    fn new(import_paths: Option<Vec<OsString>>) -> PyResult<Self> {
        let mut this = Self {
            inner: ReplImpl::new(std::io::stderr()),
        };
        if let Some(paths) = &import_paths {
            this.inner
                .cache_mut()
                .sources
                .add_import_paths(paths.into_iter());
        }
        this.inner.load_stdlib().map_err(|e| this.bail(e))?;
        Ok(this)
    }

    pub fn send(&mut self, source: &str) -> PyResult<()> {
        self.inner
            .eval(source)
            .map(|_| ())
            .map_err(|e| self.bail(e))
    }

    pub fn eval(&mut self, source: &str) -> PyResult<Option<String>> {
        Ok(
            match self.inner.eval_full(source).map_err(|e| self.bail(e))? {
                EvalResult::Evaluated(value) => Some(
                    to_json_str(value)
                        .map_err(|e| self.bail(e.with_pos_table(self.inner.pos_table().clone())))?,
                ),
                EvalResult::Bound(_) => None,
            },
        )
    }
}

/// Evaluate from a Python str of a Nickel expression to a Python str of the resulting JSON.
///
/// # Parameters
///
/// - `expr`: the Nickel expression to evaluate.
/// - `import_paths`: optional list of paths to search for imported files. In the Nickel
///   stand-alone binary, the import paths are controlled by the `NICKEL_IMPORT_PATH` environment
///   variable and the `--import-path` CLI argument. In the Python bindings, you need to provide
///   them explicitly instead.
#[pyfunction]
#[pyo3(signature = (expr, import_paths=None))]
pub fn run(expr: String, import_paths: Option<Vec<OsString>>) -> PyResult<String> {
    let mut builder = ProgramBuilder::new().add_source_string(expr, "python");
    if let Some(import_paths) = import_paths {
        builder = builder.add_import_paths(import_paths);
    }
    let mut program: Program<CacheImpl> = builder
        .build()
        .expect("building from a single in-memory source cannot fail");

    let term = program
        .eval_full_for_export()
        .map_err(|error| make_py_exception(program.files(), error))?;

    to_json_str(term).map_err(|error| {
        make_py_exception(
            program.files(),
            error.with_pos_table(program.pos_table().clone()),
        )
    })
}

#[pymodule]
mod nickel {
    #[pymodule_export]
    use super::run;

    #[pymodule_export]
    use super::Context;

    #[pymodule_export]
    use super::NickelException;
}

#[cfg(test)]
mod tests {
    use super::{Context, run};
    use pyo3::{PyResult, Python};

    #[test]
    fn run_skips_not_exported_fields() {
        Python::initialize();
        let result = Python::attach(|py| {
            run("{ blah | not_exported, foo = 1 }".to_owned(), None)
                .map_err(|e| e.value(py).to_string())
        });
        assert_eq!(result.as_deref(), Ok("{\n  \"foo\": 1\n}"));
    }

    #[test]
    fn context_state() {
        Python::initialize();
        let result = Python::attach(|_| -> PyResult<()> {
            let mut ctx = Context::new(None)?;

            ctx.send("let x = 1")?;
            assert_eq!(ctx.eval("x")?.as_deref(), Some("1"));

            assert!(ctx.eval("let y = x + x")?.is_none());
            assert_eq!(ctx.eval("y")?.as_deref(), Some("2"));

            assert_eq!(ctx.eval("let z = y + y in z + z")?.as_deref(), Some("8"));
            assert!(ctx.send("z").is_err());

            assert!(ctx.send("let z = std.fail_with \"UNFORCED\"").is_ok());
            assert!(ctx.eval("z").is_err());

            Ok(())
        });
        assert!(result.is_ok());
    }
}
