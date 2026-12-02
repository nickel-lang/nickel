# capture = 'stdout'
# command = ['export']
# extra_args = ['--format', 'yaml', '--yaml-version', '1.2']

# With `--yaml-version 1.2`, only quote what a YAML 1.2 reader would misread.
{
  booleans = ["true", "False", "yes", "No", "on", "OFF", "y", "N"],
  nulls = ["null", "~", ""],
  numbers = ["1", "-1.5", "1e308", ".inf", ".NaN", "0x1F", "0o17", "1_000", "4:30"],
}
