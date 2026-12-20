{
  a.b."c d".e = 1,
  "%{dynamic}" = 2,
  "%{dynamic}".nested = 3,
  f | Number | default = 4,
  g | String | doc "documented" | optional,
  h | priority -10 | force = 5,
  i | not_exported = 6,
  # metadata keywords are valid field names
  doc = 7,
  default.priority = 8,
  include j,
  include k | Number,
  include [l, m],
  n = { .. },
  o = { p, q, .. },
}
