# test.type = 'error'
# eval = 'typecheck'
#
# [test.metadata]
# error = 'TypecheckError::TypeMismatch'
#
# [test.metadata.expectation]
# expected = 'String'
# inferred = 'Dyn'
let x = "hi" in
{
  y = x,
  x = 1,
  z : String = y,
}
