const vm=require('node:vm'),fs=require('node:fs'),assert=require('node:assert'),{createCanvas,GlobalFonts}=require('@napi-rs/canvas');
let source=fs.readFileSync(__dirname+'/out/zrig.html','utf8');
const ids={};let n=0;for(let m of source.matchAll(/font-face\{font-family:(\w+);src:url\(data:font\/ttf;base64,([^)]+)/g)){assert(GlobalFonts.register(Buffer.from(m[2],'base64'),m[1]));n++}
assert.equal(n,4);
function el(){return {dataset:{},contains(){return false},querySelectorAll(){return []},classList:{toggle(){}},value:"",setAttribute(k,v){this[k]=v},replaceChildren(...kids){this.kids=kids},style:{},focus(){}}}
for(let m of source.matchAll(/ id="(\w+)"/g))ids[m[1]]=el()
const view=createCanvas(1,1);Object.assign(view,el(),{focus(){}});ids.view=view;
const document={querySelectorAll:()=>[],body:{dataset:{},classList:{toggle(){}}},getElementById:k=>ids[k],addEventListener(k,cb){this[k]=cb},createElement:t=>t==='canvas'?createCanvas(1,1):el(),fonts:{load:async()=>[1]}};
let now=0,seq=0;
const q=new Map();
function advance(time){
 for(;;){
 const next=[...q].sort((a,b)=>a[1].at-b[1].at)[0];
 if(!next||next[1].at>time)break;
 q.delete(next[0]);now=next[1].at;next[1].f()
 }
 now=time
}
const c=vm.createContext({console,performance:{now:()=>now},setTimeout:(f,delay)=>{q.set(++seq,{f,at:now+delay});return seq},clearTimeout:id=>q.delete(id),Image:require('@napi-rs/canvas').Image,document,location:{hash:''},window:{innerWidth:390,addEventListener(){},localStorage:{d:new Map(),getItem(k){return this.d.get(k)},setItem(k,v){this.d.set(k,v)}}},matchMedia:()=>({matches:false}),Option:function(){},setInterval:f=>{c.animate=f},assert});
delete ids.mhero;ids.phone.addEventListener=()=>{};vm.runInContext(source.split('<script>')[1].split('</script>')[0],c);
setTimeout(()=>{assert(ids.load.hidden,ids.load.textContent);
vm.runInContext(String.raw`
const tap=mhandle,send=(...keys)=>keys.forEach(act),v=()=>current(s),draft=t=>{$('mdraft').value=t;$('mdraft').oninput()};
const contains=(id,t)=>assert($(id).innerHTML.includes(t),id+' missing '+t);
const phone=()=>!$('msheet').hidden?$('mheading').textContent:'chat';
assert.equal(phone(),'Repository trust');
tap('key:t');assert.equal(phone(),'Choose a provider');tap('key:provider:0');assert.equal(phone(),'chat');
draft('Fix CSV quoting and keep JSON stable.');tap('send');assert.equal(v().status,'Running');contains('mfeed','Fix CSV');
send('write:Desktop draft');draft('Check Windows');tap('send');assert.deepEqual(v().queue,['Check Windows']);assert.equal(v().draft,'Desktop draft');
draft('Include Linux');tap('steer');assert.equal(v().steer,'Include Linux');assert.equal(v().draft,'Desktop draft');
draft('One more test');tap('send');tap('queue');tap('up:1');assert.equal(v().queue[0],'One more test');tap('remove:0');tap('back');
draft('Mobile draft');send('approvalDemo');tap('lab');tap('notif');contains('mpanel','Decision required');tap('review');tap('diff');assert.equal(phone(),'Approval request');contains('mpanel','writer.write');tap('back');assert(s.waiting);tap('review');tap('reply:0');assert(!s.waiting);assert.equal(v().draft,'Desktop draft');assert.equal($('mdraft').value,'Mobile draft');contains('mfeed','Allowed once');
assert.equal(v().audit.at(-1).via,'phone');const record=v().proofs[v().job.taskId];assert.equal(record.files.length,0);player.advance();assert.equal(record.files.length,1);assert.deepEqual(record.events.map(e=>e.type).filter(t=>['Dispatch','Mutation'].includes(t)),['Dispatch','Mutation']);tap('key:F9');assert.equal(phone(),'Evidence');tap('key:pfTab:1');contains('mpanel','src/report/csv.rs');tap('back');
tap('pause');assert.equal(v().ex.phase,'Paused');tap('pause');assert.equal(v().ex.phase,'Running');
send('questionDemo');tap('review');assert.equal(phone(),'Question');tap('reply:1');contains('mfeed','Host');
send('approvalDemo');tap('review');send('phoneDemo');assert.equal(phone(),'Request changed');tap('back');
send('approvalDemo');tap('lab');tap('disconnect');assert(mob.offline);draft('Offline draft');send('phoneDemo');tap('connect');assert.equal(phone(),'Request changed');assert.equal($('mdraft').value,'Offline draft');tap('back');
tap('commands');assert.equal(phone(),'Commands');send('filter:theme light');tap('cmd:0');assert(apStyle(s).light);assert.equal($('mdraft').value,'Offline draft');
tap('attach');tap('key:filesDemo');assert.equal(phone(),'Project files');tap('ref:0');assert($('mdraft').value.includes('@'));assert.equal(v().draft,'Desktop draft');
tap('attach');tap('key:filesDemo');tap('snap:0');assert(mfiles(v()).length);assert(!v().files?.length);tap('back');
console.log('Phone submission, draft isolation, queue, steering, requests, disconnect and evidence passed');
mview('both');send('approvalDemo');tap('review');tap('more');tap('reply:2');assert(!s.waiting);contains('mfeed','Allowed for this session');
for(let i=0;i<27;i++){
 send('exCase:'+i);assert.equal(phone(),'Execution');tap('key:exTab:3');contains('mpanel','Acceptance');tap('key:exTab:4');tap('back')
}
for(let i=0;i<15;i++){send('pfCase:'+i);assert.equal(phone(),'Evidence');tap('key:pfTab:1');tap('back')}
for(let i=1;i<=10;i++){send('F'+i);assert(!$('msheet').hidden);tap('back')}
console.log('All execution scenarios, evidence scenarios and function panels rendered');
`,c);console.log('Mobile passed')},600)
