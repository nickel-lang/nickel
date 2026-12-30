### /typed.ncl
let config : { port : Number, host : String } = { port = 1, host = "a" } in
{
  value = (config. : Number),
  nested : { port : { _ : Number } } = { port. },
}
### # Incomplete field accesses and field paths in statically typed code: completion works, and the
### # only diagnostics are the parse errors (the typechecker ignores the missing field names).
### diagnostic = ["file:///typed.ncl"]
###
### [[request]]
### type = "Completion"
### textDocument.uri = "file:///typed.ncl"
### position = { line = 2, character = 18 }
### context = { triggerKind = 2, triggerCharacter = "." }
