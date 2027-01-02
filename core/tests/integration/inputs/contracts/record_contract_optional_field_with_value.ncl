# test.type = 'error'
#
# [test.metadata]
# error = 'EvalError::BlameError'
{ a = 1, b = 2 } | { a, b | optional } | { a }
