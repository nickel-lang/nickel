# test.type = 'error'
# eval = 'full'
#
# [test.metadata]
# error = 'EvalError::BlameError'

# Applying a contract should not prevent pending field contracts from propagating.
({ value | std.number.Integer = 2 } | { value : Number }) & { value | force = 2.5 }
