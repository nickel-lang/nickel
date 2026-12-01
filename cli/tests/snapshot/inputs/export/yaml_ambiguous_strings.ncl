# capture = 'stdout'
# command = ['export']
# extra_args = ['--format', 'yaml']

# Strings which a YAML 1.1 reader would not read back as strings
# unless they are quoted. See issues #1222 and #2481.
{
  booleans = ["true", "False", "yes", "No", "on", "OFF", "y", "N"],
  nulls = ["null", "~", ""],
  numbers = ["1", "-1.5", "1e308", "1e309", ".inf", ".NaN", "0x1F", "0o17", "1_000", "4:30"],
}
