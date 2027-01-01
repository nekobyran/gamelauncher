"""Local, full-resolution UI acceptance report. No external requests."""
TEMPLATE = r'''<!doctype html>
<html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Must You 1.3.7 · 界面对照</title>
<style>
*{box-sizing:border-box}
body{margin:0;background:#fdf7ff;color:#1d1b20;font:15px/1.6 "Segoe UI","Microsoft YaHei UI",sans-serif}
main{max-width:1424px;margin:auto;padding:24px clamp(14px,4vw,56px) 48px}
h1{font-size:28px;line-height:1.4;margin:4px 0 8px} h2{font-size:19px;margin:24px 0 10px}
small,p{font-size:14px;color:#49454f}p{margin:6px 0 16px}small{color:#65558f;font-weight:600}
nav,section,.controls{display:flex;align-items:center;flex-wrap:wrap;gap:12px}
nav{margin:18px 0}
select,button{font:inherit;color:inherit;border-radius:24px;padding:9px 16px;background:#fff;border:1px solid #79747e;max-width:100%}
select{padding-right:28px}
button{cursor:pointer;background:#e8def8;color:#4a4459;border:0}
:focus-visible{outline:3px solid #65558f;outline-offset:3px}
figure{overflow:auto;border-radius:12px;margin:12px 0;background:#e6e0e9;border:1px solid #cac4d0}
#pair{position:relative;margin:auto;background:white;isolation:isolate}
img{position:absolute;display:block;left:0;top:0;max-width:none}
#new{clip-path:inset(0 0 0 var(--split))}
#pair.diff #new{clip-path:none;mix-blend-mode:difference}
#pair.diff #line{display:none}
#diff[aria-pressed=true]{background:#65558f;color:white}
#line{position:absolute;top:0;bottom:0;left:var(--split);width:2px;background:#65558f;box-shadow:0 0 0 1px white;pointer-events:none}
section>div{flex:1 1 180px;min-width:128px;border-radius:18px;background:#f2ecf4;padding:15px 20px}
strong{font-size:23px;display:block;font-weight:600}
input[type=range]{flex:1;min-width:100px;accent-color:#65558f}
table{width:100%;border-collapse:collapse;font-size:14px;white-space:nowrap}
td,th{text-align:left;padding:10px 12px;border-bottom:1px solid #cac4d0}
td:not(:first-child),th:not(:first-child){text-align:right;font-variant-numeric:tabular-nums}
tbody tr:hover{background:#f2ecf4}
a{color:#51407e;text-underline-offset:3px}
.scroll{overflow:auto} details{margin:14px 0}summary{cursor:pointer}
@media(max-width:660px){section>div{flex:1 1 42%;padding:12px}strong{font-size:18px}h1{font-size:23px}}
</style>
<main>
<small>GAME LAUNCHER　/　MUST YOU 1.3.7</small>
<h1>原版和迁移版界面对照</h1>
<!--settings-reference-->
<p>拖动滑块对照原图。选择“显示差异”后，颜色相同的区域显示为黑色。大图可以横向滚动。</p>
<nav><select id="target" aria-label="平台与构建"></select>
<select id="page" aria-label="页面"></select><a id="data">详细数据</a></nav>
<p id="summary"></p>
<section>
<div>完全相同的像素<strong id="percent"></strong></div>
<div>不同像素<strong id="pixels"></strong></div>
<div>不同颜色通道字节<strong id="bytes"></strong></div>
<div>边界完全相同的控件<strong id="bounds"></strong></div>
</section>
<h2 id="route"></h2>
<div class="controls"><button id="left">只看原版</button>
<input id="split" type="range" min="0" max="100" value="50" aria-label="原版所占比例">
<button id="right">只看迁移版</button><button id="center">左右对照</button>
<button id="diff" aria-pressed="false">显示差异</button></div>
<figure><div id="pair"><img id="old" alt="原版"><img id="new" alt="迁移版"><div id="line"></div></div></figure>
<div class="controls"><a id="a">查看原版 PNG</a><a id="b">查看迁移版 PNG</a></div>
<p id="note"></p>
<p id="catalog" hidden>原版另有一张加载了 15 张封面的截图。切换参考图只更新当前页面，汇总始终使用原始参考图。
<button id="catalog-toggle"></button></p>
<details id="geometry"><summary>核对控件位置</summary>
<p>数值为迁移版减原版，单位为像素。控件树可能把小数坐标取整，超出滚动窗口的部分也可能被裁掉。</p>
<p id="fractions"></p>
<div class="scroll"><table><thead><tr><th>控件</th><th>左边</th><th>上边</th><th>宽度</th><th>高度</th></tr></thead><tbody id="controls"></tbody></table></div></details>
<h2>本组全部页面</h2>
<div class="scroll"><table><thead><tr><th>页面</th><th>原图尺寸</th><th>像素相同</th><th>不同字节</th><th>控件边界相同</th></tr></thead><tbody id="list"></tbody></table></div>
<p>像素比较覆盖整张图，不忽略背景、状态栏、时钟或变化的内容。每个像素包含红、绿、蓝和透明度四个字节，四个字节全部相同才算该像素一致。控件统计只计算能唯一配对的同类控件。未配对的项目不计为通过。</p>
</main>
<script>
const evidence=/*MEASURED_ROUTES*/
const names={catalog:'封面与输入框调整版',adjusted:'控件与配色调整版',fonts:'字体与间距调整版',panels:'控件调整版',revised:'布局调整版',skia:'Skia 版',cpu:'CPU 版',final:'发布前验收版',loaded:'封面加载完毕',editor:'打包页边框调整版',type:'下拉框文字调整版',release:'正式构建'}
const newest=new Map()
// Targets are emitted in validation order, most recent first. Never choose
// the winner by pixel score or mix native and widget references.
for(const r of evidence){
 const id=[r.platform,r.device,r.page].join('/')
 if(!newest.has(id))newest.set(id,{...r,latest:true})
}
const byRoute=[...newest.values()].sort((a,b)=>Number(b.page==='package')-Number(a.page==='package'))
const rows=byRoute.length===evidence.length?evidence:[...byRoute,...evidence]
const el=id=>document.getElementById(id)
const build=r=>names[r.stage]||r.stage
const key=r=>[r.platform==='android'?'Android':'Windows',r.latest?'各页最近一次采集':build(r),r.device?'原版设备截图':'原版组件截图'].join(' · ')
const format=n=>n.toLocaleString('zh-CN')
const matched=r=>r.controls?.count?r.controls.identical+' / '+r.controls.count:'未配对'
const add=(tr,v)=>{const td=document.createElement('td');td.textContent=v;tr.append(td);return td}
function change(val){
 el('pair').classList.remove('diff')
 el('diff').setAttribute('aria-pressed','false')
 el('split').value=val
 el('pair').style.setProperty('--split',val+'%')
 el('line').hidden=+val===0||+val===100
}
function show(original,loaded=false){
 const r=loaded?original.loadedCatalog:original
 el('catalog').hidden=!original.loadedCatalog
 el('catalog-toggle').textContent=loaded?'返回原始参考图':'对照加载完毕的资源页'
 el('catalog-toggle').onclick=()=>show(original,!loaded)
 el('page').value=r.page
 el('route').textContent=r.label+'　'+r.width+' × '+r.height
 el('data').href=r.file
 el('pair').style.width=r.width+'px'
 el('pair').style.height=r.height+'px'
 el('old').src=el('a').href=r.reference
 el('new').src=el('b').href=r.actual
 el('percent').textContent=r.wholeClient.exactPercent+'%'
 el('pixels').textContent=format(r.wholeClient.differentPixels)
 el('bytes').textContent=format(r.wholeClient.differentBytes)
 el('bounds').textContent=matched(r)
 el('geometry').hidden=!r.controls?.count
 if(r.controls?.count)el('fractions').textContent='单项最大差值为 '+r.controls.maxDeviation+' 像素。两端分别按最近整数计时，有 '+r.controls.rounded+' 个控件的四项数据相同。汇总仍按未取整数值计算。'
 el('controls').replaceChildren()
 for(const [k,d] of Object.entries(r.controls?.deltaXYWH||{})){
  const tr=document.createElement('tr')
  for(const item of [k,...d])add(tr,item)
  el('controls').append(tr)
 }
 const notes=[]
 if(r.latest)notes.push('本页使用'+build(r)+'的实测画面。未重拍的页面保留上一次结果。')
 if(r.device && r.platform==='android')notes.push('同一台 Android 模拟器，320 × 640、160 dpi。状态栏、时间、联网内容均保留在整屏对照中。')
 if(r.device && r.platform==='windows')notes.push('原版来自 Windows 原生 Flutter 窗口，系统缩放为 100%。两侧都只比较客户区。')
 if(!r.device && r.platform==='windows' && r.page==='resources')notes.push('Flutter 组件宿主缺少目录插件，显示加载错误。此组资源页没有相同的数据状态。')
 if(!r.device && ['package','engine-status','ai-config'].includes(r.page))notes.push('Flutter 测试宿主的原生像素比为 3，导出图像时设为 1。阴影可能比原生窗口宽。')
 if(r.platform==='android'&&!r.device)notes.push('原版组件图由 Flutter 测试宿主生成，不包含系统状态栏图标。')
 if(r.platform==='android'&&!r.device&&r.page==='package')notes.push('图标说明取决于宿主平台，需要结合安卓设备图判断。')
 if(['resources','engine-status','resource-settings','downloads','ai-workbench'].includes(r.page))notes.push('页面数据取决于服务和本机组件状态。内容不同时，整图差异包含数据差异。')
 el('note').textContent=notes.join('')
}
function group(){
 const set=rows.filter(r=>key(r)===el('target').value)
 const exact=set.filter(r=>r.wholeClient.differentBytes===0).length
 const pct=100*set.reduce((n,r)=>n+r.wholeClient.exactPixels,0)/set.reduce((n,r)=>n+r.wholeClient.pixels,0)
 const bounds=set.reduce((a,r)=>[a[0]+(r.controls?.identical||0),a[1]+(r.controls?.count||0)],[0,0])
 el('summary').textContent='本组共 '+set.length+' 页，'+pct.toFixed(5)+'% 的像素完全相同，'+exact+' 页整屏字节相同。已配对的 '+bounds[1]+' 个控件中，'+bounds[0]+' 个边界相同。'
 const previous=el('page').value
 el('page').replaceChildren()
 el('list').replaceChildren()
 for(const r of set){
  el('page').add(new Option(r.label,r.page))
  const tr=document.createElement('tr')
  const jump=document.createElement('a')
  jump.href='#route'
  jump.textContent=r.label
  jump.onclick=()=>show(r)
  add(tr,'').append(jump)
  for(const item of [r.width+' × '+r.height,r.wholeClient.exactPercent+'%',format(r.wholeClient.differentBytes),matched(r)])add(tr,item)
  el('list').append(tr)
 }
 el('page').onchange=()=>show(set[el('page').selectedIndex])
 show(set.find(r=>r.page===previous)||set[0])
}
for(const g of new Set(rows.map(key)))el('target').add(new Option(g,g))
el('target').onchange=group
el('split').oninput=event=>change(event.target.value)
el('left').onclick=()=>change(100)
el('right').onclick=()=>change(0)
el('center').onclick=()=>change(50)
el('diff').onclick=()=>{
 const enabled=el('pair').classList.toggle('diff')
 el('diff').setAttribute('aria-pressed',String(enabled))
}
change(50)
group()
</script></html>'''

SETTINGS_TEMPLATE = r'''<!doctype html>
<html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>标准设置页面 1 · Must You {{VERSION}}</title>
<style>
*{box-sizing:border-box}body{margin:0;background:#fdf7ff;color:#1d1b20;font:16px/1.6 "Segoe UI","Microsoft YaHei UI",sans-serif}
main{max-width:1460px;padding:28px clamp(14px,4vw,56px);margin:auto}h1{font-size:28px;margin:14px 0 6px}
h2{font-size:20px;margin:24px 0 8px}a{color:#51407e}nav{display:flex;gap:6px;flex-wrap:wrap}
button{border:1px solid #cac4d0;border-radius:24px;background:transparent;padding:8px 16px;cursor:pointer;color:inherit;font:inherit}
button[aria-pressed=true]{background:#65558f;color:white}
section{display:grid;grid-template-columns:minmax(0,4fr) minmax(200px,1fr);gap:20px}
figure{margin:0}img{display:block;width:100%;height:auto;margin:8px 0;border:1px solid #cac4d0;border-radius:12px}
details{margin:12px 0}summary{cursor:pointer}article{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px}
@media(max-width:720px){section,article{grid-template-columns:1fr}#android{max-width:360px}}
</style>
<main>
<a href="MustYou-{{VERSION}}-UI.html">返回逐页对照</a>
<h1>标准设置页面 1 与首次设置</h1>
<p>选择分类查看原始截图和控件记录。宽屏入口默认显示外观详情，窄屏入口显示分类列表。这里不使用旧版横向标签页计算一致率。</p>
<nav aria-label="设置分类"></nav>
<section><div id="windows"></div><div id="android"></div></section>
<aside></aside>
</main>
<script>
const data=/*SETTINGS_EVIDENCE*/
function picture(file,label){
 const link=document.createElement('a')
 link.href=file
 const img=new Image()
 img.src=file
 img.alt=label
 link.append(img)
 return link
}
const nav=document.querySelector('nav')
const pages=data.screens.slice()
for(const [id,captures] of Object.entries(data.setup||{})){
 pages.push({title:id==='setup'?'首次开始设置':'选择运行组件',captures})
}
for(const screen of pages){
 const button=document.createElement('button')
 button.textContent=screen.title
 button.onclick=()=>{
  for(const b of nav.children)b.setAttribute('aria-pressed',String(b===button))
  for(const [id,name] of [['windows','Windows x64'],['android','Android ARM64']]){
   const host=document.getElementById(id)
   const heading=document.createElement('h2')
   heading.textContent=name+' · '+screen.title
   host.replaceChildren(heading)
   const sample=screen.captures[id]
   if(!sample){host.append('未采集');continue}
   const log=document.createElement('a')
   log.href=sample.tree
   log.textContent='查看控件记录'
   host.append(picture(sample.image,heading.textContent),log)
   if(sample.reference){
    const score=document.createElement('p')
    const note=id==='windows'?'两侧均包含完整标题栏。':'两侧均保留系统状态栏。'
    score.textContent='同机 Flutter 首屏对照中，相同像素占 '+sample.pixels.exactPercent+'%，相差 '+sample.pixels.differentBytes+' 个颜色通道字节。'+note+'首次设置单独列出，不计入主报告。'
    host.append(score,picture(sample.reference,'Flutter 首次开始设置'))
   }
  }
 }
 nav.append(button)
}
nav.firstElementChild.click()
for(const group of data.androidMotion||[]){
 const panel=document.createElement('details')
 const title=document.createElement('summary')
 title.textContent='Android · '+group.title
 panel.append(title)
 for(const [platform,sample] of Object.entries(group.steps)){
  const text=document.createElement('p')
  text.textContent=platform+' 采集 '+sample.count+' 帧。中间帧在发出点击命令后 '+sample.ms+' 毫秒开始采样。两个应用独立计时，此处不作逐帧一致判定。'
  const frames=document.createElement('article')
  for(const [key,label] of [['before','初始帧'],['middle','过渡帧'],['end','结束帧']]){
   frames.append(picture(sample.stem+'-'+key+'.png',label))
  }
  const source=document.createElement('a')
  source.href=sample.stem+'.json'
  source.textContent='查看全部采样'
  panel.append(text,frames,source)
 }
 document.querySelector('aside').append(panel)
}
if(data.windows?.length){
 const heading=document.createElement('h2')
 heading.textContent='Windows 最终构建完整窗口'
 document.querySelector('aside').append(heading)
 for(const sample of data.windows){
  const panel=document.createElement('details')
  const title=document.createElement('summary')
  title.textContent=sample.title
  const tree=document.createElement('a')
  tree.href=sample.tree
  tree.textContent='查看控件记录'
  panel.append(title,picture(sample.image,sample.title),tree)
  document.querySelector('aside').append(panel)
 }
}
for(const [id,record] of Object.entries(data.motion)){
 const panel=document.createElement('details')
 const title=document.createElement('summary')
 title.textContent='Windows · '+(id==='settings'?'设置详情':'主导航')+'渐隐'
 const [ms,oldLevel,newLevel]=record.frame
 const text=document.createElement('p')
 text.textContent='第 '+ms+' 毫秒的采样中，旧页与新页的对比度分别为各自完整画面的 '+(100*oldLevel).toFixed(1)+'% 和 '+(100*newLevel).toFixed(1)+'%。这些数值不代表逐帧一致率。'
 const frames=document.createElement('article')
 for(const [key,label] of [['before','初始帧'],['middle','过渡帧'],['end','结束帧']]){
  const figure=document.createElement('figure')
  figure.append(picture(record.stem+'-'+key+'.png',label),label)
  frames.append(figure)
 }
 const source=document.createElement('a')
 source.href=record.stem+'.json'
 source.textContent='查看全部采样'
 panel.append(title,text,frames,source)
 document.querySelector('aside').append(panel)
}
</script></html>'''
