# test.type = 'error'
#
# [test.metadata]
# error = 'ParseError::DuplicateIdentInRecordPattern'
#
# [test.metadata.expectation]
# ident = 'y'
let { a = x @ y, b = y } = { a = 1, b = 2 } in
y
