(async()=>{
const wait=ms=>new Promise(r=>setTimeout(r,ms));
const $=id=>document.getElementById(id);
const until=async(f,n=100)=>{for(let i=0;i<n&&!f();i++)await wait(100)};
const messages=[];
addEventListener('message',e=>{if(e.data&&e.data.chartedcode===1)messages.push(e.data)});
const snap=()=>{const tabs=Object.fromEntries([...document.querySelectorAll('nav button')].map(b=>[b.dataset.view,b.getAttribute('aria-selected')]));
 const visible=[...document.querySelectorAll('iframe')].filter(f=>!f.classList.contains('hidden')).map(f=>f.title);
 return{tabs,visible,summaryHidden:$('summary').classList.contains('hidden'),status:$('status').textContent,current:$('current').textContent,
  flowDisabled:$('go-flow').disabled,callsDisabled:$('go-calls').disabled,frames:document.querySelectorAll('iframe').length,
  sandbox:[...document.querySelectorAll('iframe')].map(f=>f.getAttribute('sandbox')),hash:location.hash,state:window.__hub.state}};
const log={};
await wait(500);
log.initial=snap();
log.rows={complex:[...document.querySelectorAll('#summary .lists > div')].map(d=>({title:d.querySelector('h2').textContent,rows:[...d.querySelectorAll('li')].map(li=>({n:li.querySelector('.n').textContent,name:li.querySelector('button span').textContent}))}))};
log.counts=[...document.querySelectorAll('dl.counts dt')].map((dt,i)=>[dt.textContent,document.querySelectorAll('dl.counts dd')[i].textContent]);
// open the most complex function from the summary
const first=document.querySelector('#summary .lists > div button');
const name=first.querySelector('span').textContent;
first.click();
await until(()=>messages.some(m=>m.type==='state'&&m.function));
log.afterRow={name,...snap(),messages:messages.slice()};
// switch to calls for the same function using the toolbar button
messages.length=0;
$('go-calls').click();
await until(()=>messages.some(m=>m.type==='state'&&m.function));
log.afterCalls={...snap(),messages:messages.slice()};
// and back to flow
messages.length=0;
$('go-flow').click();
await wait(1500);
log.afterFlow={...snap(),messages:messages.slice()};
// tab to classes, then back to summary
document.querySelector('nav button[data-view=classes]').click();await wait(500);log.classes=snap();
document.querySelector('nav button[data-view=summary]').click();await wait(200);log.back=snap();
// a message from the hub's own page about a function that does not exist must not break anything
const before=snap().frames;
frames_ok:{const f=document.querySelector('iframe');f.contentWindow.postMessage({chartedcode:1,type:'show',function:'nope::missing'},'*');await wait(500)}
log.bogus={framesBefore:before,framesAfter:snap().frames};
const pre=document.createElement('pre');pre.id='log';pre.textContent=JSON.stringify(log);document.body.appendChild(pre);
})();
