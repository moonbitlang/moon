const output = {
  vars: {},
  link_configs: [
    {
      package: 'repro/link',
      link_flags: '-lresolv',
    },
  ],
}
console.log(JSON.stringify(output))
