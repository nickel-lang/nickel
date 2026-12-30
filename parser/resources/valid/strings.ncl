[
  "plain",
  "escapes: \n \t \" \\ \%{",
  "interpolation: %{x} and %{ {a = "nested %{y}"}.a }",
  m%"
    multiline
      indented %{x}
    stripped
  "%,
  m%%"raw %{not interpolated} %%{interpolated}"%%,
  js2-s%"symbolic %{x}"%,
  'plain_tag,
  '"quoted tag",
]
