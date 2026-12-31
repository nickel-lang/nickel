# capture = 'stderr'
# command = ['export']
# extra_args = ['--format', 'kdl']
[
  {
    name = "parent",
    children = [{ name = "child", properties = { key.value = [1, 2] } }],
  },
]
