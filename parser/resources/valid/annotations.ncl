let x : Number | doc "a number" = 1 in
let f | Number -> Number = fun x => x in
let { a, b } | { a : Number, b : String } = { a = 1, b = "b" } in
let rec even = fun n => if n == 0 then true else odd (n - 1),
    odd = fun n => if n == 0 then false else even (n - 1)
in
(x + 1 | Number : Number | std.contract.not Bool)
