let f : forall a b. a -> (b -> a) -> Array a = null in
let g : forall r. [| 'A, 'B Number, '"quoted tag" ; r |] -> Number = null in
let h : forall r. {x : Number; r} -> {x : Number; r} = null in
let i : _ -> Array (Array _) = null in
let j : Dyn -> Number -> String -> Bool = null in
let k : {_ : Number} | std.contract.Sequence [Number, Number] = null in
null
