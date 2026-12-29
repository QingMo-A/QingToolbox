<script setup lang="ts">
defineProps<{name:string}>()
const paths:Record<string,string>={
  link:'M9 15l6-6M10 6l2-2a5.66 5.66 0 0 1 8 8l-3 3M14 18l-2 2a5.66 5.66 0 0 1-8-8l3-3',
  eq:'M3 10v4M7.5 6v12M12 3v18M16.5 8v8M21 10v4',
  external:'M14 4h6v6M20 4 10 14M10 5H5v14h14v-5',
  disc:'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM14 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM6 12a6 6 0 0 1 6-6M18 12a6 6 0 0 1-6 6',
  online:'M5 17a5 5 0 0 1-1-9 7 7 0 0 1 13-1 5 5 0 0 1 2 10M14 18V9l4-1M14 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0',
  download:'M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4',
  info:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0ZM12 11v6m0-10v.4',
  home:'M3 10 12 3l9 7v9a2 2 0 0 1-2 2h-5v-7h-4v7H5a2 2 0 0 1-2-2Z',
  arrow:'M5 12h14m-6-6 6 6-6 6',
  workshop:'M12 3 2 8l10 5 10-5-10-5ZM2 12l10 5 10-5M2 16l10 5 10-5',
  folder:'M3 6V5a1 1 0 011-1h5l2 3h9a1 1 0 011 1v10a2 2 0 01-2 2H5a2 2 0 01-2-2V6Z',
  open:'M12 4v16M4 12h16',
  image:'M5 3h14q2 0 2 2v14q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM3 17l6-6 5 5 3-3 4 4M15 8a1 1 0 1 0 2 0 1 1 0 0 0-2 0',
  video:'M5 3h14q2 0 2 2v14q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM10 8l6 4-6 4z',
  audio:'M9 17V6l11-3v12M9 17a3 3 0 1 1-6 0 3 3 0 0 1 6 0M20 15a3 3 0 1 1-6 0 3 3 0 0 1 6 0',
  heart:'M12 21S2 15 2 8.5C2 3 9 1.5 12 7c3-5.5 10-4 10 1.5C22 15 12 21 12 21Z',
  recent:'M3 11a9 9 0 1 1 2 7M3 5v6h6M12 7v5l4 2',
  search:'M18 10a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0ZM16 16l5 5',
  refresh:'M20 10a8 8 0 1 0-1 7M20 4v6h-6',
  play:'M6 4l13 8-13 8z', pause:'M7 5v14M17 5v14',
  prev:'M5 5v14M19 5 8 12l11 7z',next:'M19 5v14M5 5l11 7-11 7z',
  close:'M5 5l14 14M19 5 5 19',mini:'M4 12h16',max:'M5 5h14v14H5z',
  settings:'M4 7h4m4 0h8M4 17h9m4 0h3M8 4v6m8 4v6',
  back:'M20 12H4l7-7M4 12l7 7',full:'M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5',
  volume:'M3 9h4l5-5v16l-5-5H3zM16 9q3 3 0 6m3-9q6 6 0 12',
  pin:'M9 3h6v5l4 6H5l4-6zM12 14v7',queue:'M4 6h16M4 12h16M4 18h10',
  loop:'M4 11V9a3 3 0 013-3h12l-3-3m3 3-3 3M20 13v2a3 3 0 01-3 3H5l3 3m-3-3 3-3',
  shuffle:'M3 6h2c7 0 7 12 14 12h2l-3-3m3 3-3 3M3 18h2q3 0 5-4m4-5q2-3 5-3h2l-3-3m3 3-3 3'
}
</script>
<template><svg width="19" height="19" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none" aria-hidden="true"><path :d="paths[name]"/></svg></template>
