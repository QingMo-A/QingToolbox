<script setup lang="ts">
import G from './Glyph.vue'
defineEmits<{pick:[],tab:[page:string]}>()
const sections=[['video','视频'],['image','图片'],['audio','音乐']]
</script>
<template>
<section class="home" aria-label="青影主页">
  <svg class="landscape" aria-hidden="true" viewBox="0 0 1000 720" preserveAspectRatio="none">
    <defs>
      <linearGradient id="sky" x2="0" y2="1">
        <stop stop-color="var(--zenith)"/><stop offset=".63" stop-color="var(--sky)"/>
        <stop offset="1" stop-color="var(--mist)"/>
      </linearGradient>
      <linearGradient id="lake" x2="0" y2="1">
        <stop stop-color="var(--mist)"/><stop offset=".18" stop-color="var(--sky)"/>
        <stop offset="1" stop-color="var(--deep)"/>
      </linearGradient>
      <linearGradient id="bank" x2="0" y2="1"><stop stop-color="var(--near)"/><stop offset="1" stop-color="var(--deep)"/></linearGradient>
      <radialGradient id="horizon"><stop stop-color="#ffedba" stop-opacity=".7"/><stop offset="1" stop-color="#ffe5a1" stop-opacity="0"/></radialGradient>
      <g id="ridge">
        <path fill="var(--sky)" opacity=".43" d="M0 416V187L95 244 164 239 260 281 312 276 410 327 455 320 481 328 531 312 577 324 614 317 660 345 723 338 768 313 799 318 883 267 955 266 1000 229V416Z"/>
        <path fill="var(--far)" opacity=".75" d="M0 412V220L126 269 166 264 248 292 315 294 360 322 421 329 478 354 518 351 561 371 634 368 673 384 727 381 797 352 848 349 954 296 1000 303V412Z"/>
        <path fill="var(--mid)" d="M0 413V241L81 271 160 300 207 298 290 341 347 348 413 366 462 366 529 397 590 406 690 414Z"/>
        <path fill="var(--near)" d="M1000 415V271L956 301 934 306 904 335 882 343 856 367 811 378 789 393 741 406 699 410 673 415Z"/>
        <g fill="var(--near)">
          <path v-for="i in 88" :key="i" :transform="'translate('+(802+i*2.3)+' '+(396-i*1.3+7*Math.sin(i*.19))+') scale('+(0.4+(i%7)*.18)+')'" d="M0 0l-5 5 3-10-2 1 4-15 4 15-2-1 3 10Z"/>
        </g>
      </g>
    </defs>
    <path fill="url(#sky)" d="M0 0H1000V416H0Z"/>
    <path fill="url(#lake)" d="M0 415H1000V720H0Z"/>
    <ellipse cx="730" cy="395" rx="425" ry="235" fill="url(#horizon)"/>
    <g fill="#fff" class="stars"><circle v-for="i in 63" :key="i" :cx="(i*193)%1000" :cy="(i*i*53)%255" :r=".6+i%4*.22" :opacity=".2+i%6*.1"/></g>
    <use href="#ridge"/>
    <use href="#ridge" transform="translate(0 669.6) scale(1 -.61)" opacity=".54"/>
    <path d="M0 415H1000" stroke="var(--mist)" stroke-width="2" opacity=".6"/>
    <g stroke="#ffeac1" stroke-linecap="round" class="ripples">
      <path v-for="i in 41" :key="i" :opacity=".6-i*.013" :stroke-width="i%3===1?1.5:.7" :d="'M'+(725+Math.sin(i*13)*i*1.9-i*.7)+' '+(416+i*3.5)+'h'+(4+(i*29)%40)"/>
    </g>
    <g stroke="var(--mist)" opacity=".25">
      <path v-for="i in 55" :key="i" :d="'M'+((i*97)%1000)+' '+(421+(i*i*7)%180)+'h'+(5+(i*13)%80)"/>
    </g>
    <g fill="var(--deep)" class="boat">
      <path d="M620 467Q650 471 685 465L677 472H630Z"/>
      <path d="M639 468V458Q646 448 663 456L670 467Z"/>
      <path d="M670 466l8-19" stroke="var(--deep)" stroke-width="1.4"/>
      <rect x="645" y="458" width="10" height="7" rx="1" fill="#ffd88f"/>
      <path d="M650 457v10" stroke="var(--deep)"/>
      <ellipse cx="652" cy="474" rx="37" ry="1.4" opacity=".42"/>
      <path d="M643 476h13m-11 4h7m-3 4h9" stroke="#ffd88f" opacity=".7"/>
    </g>
    <path fill="url(#bank)" d="M0 331L90 370 164 389 217 415 332 431 384 442 430 447 283 455 213 475 182 492 72 518 0 520Z"/>
    <path fill="var(--deep)" opacity=".8" d="M0 504L221 527 289 554 383 572 470 630 0 690Z"/>
    <g fill="none" stroke="var(--mid)" stroke-width="2" stroke-linecap="round">
      <path d="M808 223q7-2 12 3 3-8 12-10M838 242q5-2 9 2 3-6 9-6M784 248q5 0 8 3 3-5 7-6"/>
    </g>
  </svg>
  <div class="moon" aria-hidden="true"></div>
  <div class="shade" aria-hidden="true"></div>
  <div class="welcome">
    <div class="wordmark">QING PLAYER</div>
    <h1>青影</h1>
    <p>拖入视频、图片或音乐，直接打开</p>
    <button class="launch" @click="$emit('pick')" aria-keyshortcuts="Control+O">
      <G name="folder"/>打开文件 <kbd>Ctrl + O</kbd>
    </button>
  </div>
  <div class="shelf" role="group" aria-label="浏览媒体库">
    <button v-for="[key,label] in sections" :key="key" @click="$emit('tab',key)">
      <i><G :name="key"/></i>{{label}}<G name="arrow"/>
    </button>
  </div>
</section>
</template>
<style scoped>
.home{
  --zenith:#0a192e;--sky:#24647a;--mist:#ade8d7;--deep:#08192a;
  --far:#468493;--mid:#20516a;--near:#113549;
  flex:1;position:relative;isolation:isolate;min-width:0;overflow:hidden;container-type:size;
  background:var(--deep);color:#f3fffc;--side:clamp(32px,7cqw,108px)
}
.landscape,.shade{position:absolute;inset:0;width:100%;height:100%;pointer-events:none}
.shade{background:linear-gradient(90deg,#091b30d9,transparent 68%),linear-gradient(0deg,#061426b8,transparent 34%)}
.moon{position:absolute;left:72.8%;top:34%;width:min(11cqw,16cqh);aspect-ratio:1;transform:translate(-50%,-50%);border-radius:50%;background:linear-gradient(#fffce6,#ffe4af);box-shadow:0 0 35px #fff5b65c,0 0 100px 35px #ffebaa2b}
.welcome{position:absolute;left:var(--side);top:42%;transform:translateY(-50%)}
.wordmark{font:600 clamp(10px,1.3cqw,15px)/1.3 system-ui;letter-spacing:.34em;color:#97f4dc;display:flex;align-items:center;gap:12px}
.wordmark:before{content:'';width:26px;height:2px;background:currentColor}
h1{font-size:clamp(42px,min(8cqw,12cqh),96px);font-weight:700;letter-spacing:.1em;line-height:1.28;margin:12px 0}
p{font-size:clamp(14px,1.65cqw,19px);color:#dbebf3;letter-spacing:.03em}
.launch,.shelf button{font-weight:600;transition:transform .25s,box-shadow .25s,background-color .25s}
.home button.launch{margin-top:clamp(18px,5cqh,48px);padding:0 18px 0 22px;height:clamp(44px,7.4cqh,58px);gap:11px;background:color-mix(in srgb,var(--tint) 50%,#baffee);color:#0a2932;font-size:16px;border-radius:14px;box-shadow:0 8px 24px #082a3d50,inset 0 1px #ffffff9c}
.home button.launch:hover{transform:translateY(-2px);box-shadow:0 10px 30px #4decb32b,inset 0 1px white}
kbd{font:500 12px system-ui;border-radius:6px;padding:3px 7px;background:#0a344012;margin-left:16px}
.shelf{position:absolute;left:var(--side);right:var(--side);bottom:clamp(20px,8cqh,84px);display:grid;grid-template-columns:repeat(3,minmax(0,1fr));border:1px solid #ffffff29;box-shadow:inset 0 1px #ffffff0b,0 14px 36px #03132122;border-radius:21px;padding:8px;background:#ffffff0d;backdrop-filter:blur(16px)}
.shelf button{justify-content:flex-start;gap:clamp(8px,1.5cqw,20px);padding:clamp(7px,2.4cqh,22px) clamp(10px,2cqw,26px);border-radius:14px;font-size:clamp(14px,1.8cqw,19px);position:relative}
.shelf button+button:before{content:'';position:absolute;left:0;width:1px;height:48%;background:#ffffff26}
.shelf i{display:grid;place-items:center;color:#91f0df;background:#78f7df14;border-radius:13px;width:clamp(34px,5cqw,52px);aspect-ratio:1}
.shelf button:nth-child(2) i{color:#aecfff;background:#89b3ff1a}
.shelf button:last-child i{color:#f5d29c;background:#ffce8717}
.shelf button>svg{margin-left:auto;opacity:.5;transition:transform .25s,opacity .25s}
.shelf button:hover>svg{transform:translateX(3px);opacity:1}
.home button:active{transform:scale(.98)}
[data-mode=light] .home{--zenith:#9ecde6;--sky:#94c7d6;--mist:#f6f7dc;--far:#70a7b6;--mid:#46859a;--near:#265e72;--deep:#18465c;color:#10344a}
[data-mode=light] .shade{background:linear-gradient(90deg,#ecf9ffd1,transparent 68%)}
[data-mode=light] .wordmark{color:#126362}
[data-mode=light] p{color:#214558}
[data-mode=light] .shelf{background:#f3fbffb5;border-color:#ffffff82}
[data-mode=light] .shelf button:nth-child(n) i{color:#215676;background:#32769a14}
[data-mode=light] .shelf button:hover{background-color:#ffffff68}
[data-mode=light] .shelf button+button:before{background:#12324e22}
[data-mode=light] .stars{opacity:.3}
@container (max-width:680px){.shelf button>svg{display:none}.shelf button{justify-content:center}.shelf{padding:5px}}
@container (max-height:460px){.shelf{bottom:16px}.welcome{top:39%}h1{margin:6px 0}.launch{margin-top:16px}}
@media(prefers-reduced-motion:no-preference){
  .boat{animation:drift 7s ease-in-out alternate infinite}
  .ripples{animation:glimmer 4s ease-in-out alternate infinite}
  @keyframes drift{to{transform:translate(9px,-1px)}}
  @keyframes glimmer{to{opacity:.5;transform:translateX(-5px)}}
}
</style>
