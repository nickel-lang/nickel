# capture = 'all'
# command = ['export']

# The contracts of a field are applied once, however many times the field is accessed.
let C = std.contract.from_predicate (fun x => std.trace "checked" true) in
let r = { x | C = 2 } in
let s = { y = 1 } | { y | C } in
r.x + r.x + s.y + s.y
