// The dependency page: selecting a package and an import, clearing, and changing what is shown.
(async()=>{
const wait=ms=>new Promise(r=>setTimeout(r,ms));
const $=id=>document.getElementById(id);
const ready=async()=>{await wait(50);for(let i=0;i<200&&!document.body.dataset.ready;i++)await wait(100)};
const rerender=async(fn)=>{delete document.body.dataset.ready;fn();await ready();await wait(100)};
const toggle=id=>rerender(()=>{$(id).checked=!$(id).checked;$(id).dispatchEvent(new Event('change'))});
const snap=label=>{const s=window.__deps.state;log.push({label,depth:s.depth,selected:s.selected?(s.selected.node||(s.selected.edge.from+'>'+s.selected.edge.to)):null,
 nodes:s.nodes,edges:s.edges,dimmed:document.querySelectorAll('#g .dim').length,side:$('side').innerText,hint:$('hint').textContent,
 stats:$('stats').textContent})};
const log=[];
await ready();snap('start');
document.querySelector('#g g[data-id="shop.core"]').dispatchEvent(new MouseEvent('click',{bubbles:true}));await wait(100);snap('package');
const hit=[...document.querySelectorAll('#g path')].find(p=>{const t=p.querySelector('title');return t&&t.textContent.startsWith('shop.core → shop.services')});
hit.dispatchEvent(new MouseEvent('click',{bubbles:true}));await wait(100);snap('import');
$('v').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,clientX:5,clientY:5}));$('v').dispatchEvent(new MouseEvent('click',{bubbles:true}));await wait(100);snap('background');
await toggle('k-reduce');snap('every import');
await toggle('k-stdlib');snap('stdlib');
await rerender(()=>{$('depth').value='3';$('depth').dispatchEvent(new Event('change'))});snap('modules');
const pre=document.createElement('pre');pre.id='log';pre.textContent=JSON.stringify(log);document.body.appendChild(pre);
})();
