const vm=require('node:vm'),fs=require('node:fs'),assert=require('node:assert'),{createCanvas,GlobalFonts}=require('@napi-rs/canvas');
let source=fs.readFileSync(__dirname+'/out/zrig.html','utf8');
const ids={};let n=0;for(let m of source.matchAll(/font-face\{font-family:(\w+);src:url\(data:font\/ttf;base64,([^)]+)/g)){assert(GlobalFonts.register(Buffer.from(m[2],'base64'),m[1]));n++}
assert.equal(n,4);
function el(){return {setAttribute(k,v){this[k]=v},replaceChildren(...kids){this.kids=kids},style:{},focus(){}}}
for(let m of source.matchAll(/ id="(\w+)"/g))ids[m[1]]=el()
const view=createCanvas(1,1);Object.assign(view,el(),{focus(){}});ids.view=view;
const document={querySelectorAll:()=>[],body:{classList:{toggle(){}}},getElementById:k=>ids[k],addEventListener(k,cb){this[k]=cb},createElement:t=>t==='canvas'?createCanvas(1,1):el(),fonts:{load:async()=>[1]}};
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
const c=vm.createContext({performance:{now:()=>now},setTimeout:(f,delay)=>{q.set(++seq,{f,at:now+delay});return seq},clearTimeout:id=>q.delete(id),Image:require('@napi-rs/canvas').Image,document,location:{hash:''},window:{localStorage:{d:new Map(),getItem(k){return this.d.get(k)},setItem(k,v){this.d.set(k,v)}}},matchMedia:()=>({matches:false}),Option:function(){},setInterval:f=>{c.animate=f},assert});
vm.runInContext(source.split('<script>')[1].split('</script>')[0],c);
setTimeout(()=>{assert(ids.load.hidden,ids.load.textContent);
vm.runInContext(String.raw`
const shown=()=>$('read').textContent,cur=()=>s.list.find(v=>v.id===s.active);
const send=(...keys)=>keys.forEach(act);
const press=(key,target=view)=>{let handled=false;document.keydown({target,key,preventDefault(){handled=true}});return handled};
refresh();
const input=$('query');
const type=t=>{for(const key of t)assert(press(key))};
const toggle=()=>$('simulate').onchange({target:{value:'switchAgent'}});
const ctrl=key=>{let handled=false;document.keydown({target:view,key,ctrlKey:true,preventDefault(){handled=true}});assert(handled)};
const stepMany=n=>{for(let i=0;i<n;i++)player.advance();refresh()};
const xcmd=k=>{ctrl('k');press(k)};
for(const minimal of [false,true]){
 const snap=name=>assert(grid.length===24&&grid.every(row=>row.length===76),name);
 window.localStorage.d.clear();send('restart');if(s.min!==minimal)send('style');
 type('Fix CSV quoting and run the export tests.');press('Enter');stepMany(26);
 press('Tab');press(' ');press('ArrowLeft');press('ArrowLeft');snap('approval');press('Enter');
 ctrl('o');snap('mode');press(' ');snap('details');press('p');snap('rules');press('Escape');
 type('g');snap('grant');press('Escape');press('Escape');press('Escape');
 xcmd('n');xcmd('n');stepMany(18);snap('network');xcmd('x');snap('why');
 press('Escape');ctrl('o');type('d');snap('journal');press('Escape');press('Escape');send('finishDemo');
 xcmd('b');snap('cache');press('Tab');snap('need');type('c');xcmd('z');snap('reduce');xcmd('z');snap('lost');xcmd('z');
 press('F8');type('export audit');press('Enter');snap('export');
 assert(shown().includes('Export audit log'));
 let content=null,downloaded='';
 const Blob=class {constructor(parts){content=parts[0]}};
 const URL={createObjectURL(){return 'blob:test'},revokeObjectURL(){}};
 document.body.appendChild=a=>{a.click=()=>downloaded=a.download;a.remove=()=>{}};
 globalThis.Blob=Blob;globalThis.URL=URL;
 press('Enter');assert(downloaded.startsWith('zrig-decisions-'));assert(JSON.parse(content).decisions.length>=8);
 press('Escape');send('finishDemo');ctrl('o');press('ArrowUp');press('Enter');snap('confirm');type('y');assert(cur().permission===2);
}

{
const paste=text=>{let handled=false;document.paste({target:view,clipboardData:{getData:()=>text},preventDefault(){handled=true}});assert(handled)};
for(const minimal of [false,true]){
 const snap=x=>{assert(grid.length===24&&grid.every(r=>r.length===76));assert(shown().length,x)};
 window.localStorage.d.clear();send('restart');if(s.min!==minimal)send('style');
 type('Review the CSV export tests.');press('Enter');stepMany(12);send('slashDemo');type('settings');press('Enter');snap('all');
 type('compact');snap('filter');press('Enter');press('ArrowDown');snap('choose');press('Enter');press('ArrowDown');snap('scope');press('Enter');snap('saved');
 assert(shown().includes('Ask first'),shown());press(' ');snap('source');press('Delete');snap('reset');press('Enter');assert(shown().includes('Auto'));
 press('Escape');send('slashDemo');type('settings appearance');press('Enter');press('Enter');snap('preview');press('Escape');press('Escape');
 send('slashDemo');type('config edit');press('Enter');snap('edit');paste('\n[context]\nautocompact = "manual"\n');ctrl('x');snap('reload');
 assert(shown().includes('Review reload'),shown());press('Enter');press('Escape');assert.equal(cur().policy,2);
 send('slashDemo');type('set context.attachment_warning 2345');press('Enter');snap('number');press('Enter');assert(shown().includes('2,345'),shown());
 press('Escape');send('slashDemo');type('config export');press('Enter');snap('export');
 let file=null;globalThis.Blob=class{constructor(parts){file=parts[0]}};globalThis.URL={createObjectURL:()=>'blob:test',revokeObjectURL(){}};
 document.body.appendChild=a=>{a.click=()=>{};a.remove=()=>{}};
 press('Enter');assert(file.includes('attachment_warning = 2345'));
}
}
window.localStorage.d.clear();send("restart");
for(const minimal of [false,true]){
 const snap=name=>{assert(grid.length===24&&grid.every(r=>r.length===76));assert(shown().length,name)};
 window.localStorage.d.clear();send('restart');if(s.min!==minimal)send('style');
 type('Review the CSV export tests.');press('Enter');stepMany(45);type('Include a minimal example.');
 press('F8');type('plugins');press('Enter');press('ArrowDown');press('ArrowDown');snap('list');
 press('Enter');snap('detail');press('Enter');press('ArrowDown');press('ArrowDown');snap('tools');
 press('R');snap('approval');assert(shown().includes('Approval request'),shown());press(' ');snap('raw');press(' ');press('ArrowLeft');snap('allow');press('Enter');snap('result');
 press('d');snap('audit');press('Escape');assert.equal(cur().draft,'Include a minimal example.');
 const slash=t=>{send('slashDemo');type(t);press('Enter')};
 slash('mcp docs');snap('docs');press('Enter');snap('output');press('Escape');snap('f5');press('F6');snap('f6');type('x');snap('usage');
 send('extDemo:interrupt');press('ArrowLeft');press('Enter');snap('unknown');
 send('extDemo:drop');snap('retry');stepMany(24);snap('after');
 send('extDemo:linear');press('Enter');snap('auth');type('y');snap('signin');
 send('extDemo:import');press('Enter');snap('import');press('y');snap('imported');
 send('extDemo:plugins');press('Tab');snap('filter');press('Tab');type('github');press('Enter');press('Enter');press('Enter');snap('edit');press('Escape');press(' ');snap('why');
 send('extDemo:change');snap('trust');press('y');snap('changed');
 send('extDemo:project');snap('project');
 send('extDemo:plugins');press('Escape');press('F4');press('Enter');snap('sub');type('m');snap('role');
 assert.equal(cur().draft,'Include a minimal example.');
}

window.localStorage.d.clear();send('restart');
for(const min of [false,true]){
 window.localStorage.d.clear();send('restart');if(s.min!==min)send('style');
 const snap=n=>{assert(grid.length===24&&grid.every(r=>r.length===76),n)};
 const slash=q=>{send('slashDemo');type(q);press('Enter')};
 type('Review the CSV export tests.');press('Enter');stepMany(16);type('Include a minimal example.');
 slash('skills');press('ArrowDown');snap('skills');press('Enter');snap('detail');press('Enter');snap('file');press('Escape');press('Escape');press('Escape');
 slash('instructions');press('ArrowDown');press('ArrowDown');snap('instructions');press('!');snap('combined');press('Escape');press('Escape');
 slash('memory');snap('memory');press(' ');snap('why');press('Escape');press('Escape');
 slash('remember Use the Linux runner for CSV regression tests.');snap('save');press('Enter');snap('saved');press('Escape');
 press('F6');snap('usage');type('g');snap('guidance');press('Escape');press('Escape');
 assert.equal(cur().draft,'Include a minimal example.');
 slash('skill create');snap('edit');ctrl('x');snap('diff');type('y');snap('created');press('Escape');
 send('restart');slash('memory Linux');assert(shown().includes('Linux'),shown());snap('restart');
}

window.localStorage.d.clear();send('restart');
class FileReader{
 readAsDataURL(file){this.result='data:'+file.type+';base64,AA==';this.onload()}
}
(async()=>{
for(const minimal of [false,true]){
 window.localStorage.d.clear();send('restart');if(s.min!==minimal)send('style');
 const file=(name,data)=>({name,size:data.length,text:async()=>data,type:'text/plain'});
 const drop=async(...files)=>document.drop({dataTransfer:{files},preventDefault(){}});
 type('Check this ');
 await drop(file('first.txt','first'),file('second.txt','second'));
 assert.equal(cur().files.length,2);assert.equal(cur().files[0].body,'first');
 await document.paste({target:view,preventDefault(){},clipboardData:{files:[{type:'image/png',name:'clip.png',size:100}]}});
 assert.equal(cur().files[2].body,'data:image/png;base64,AA==');
 await drop(file('first.txt','changed'));assert(shown().includes('File changed'));press('r');assert.equal(cur().files[0].body,'changed');
 send('restart');assert.equal(cur().files.length,3);
 press('Enter');assert(shown().includes('Local snapshot needs review'));
 type('kkk');assert.equal(cur().job.files.length,3);
 assert.equal(cur().job.files[2].body,'data:image/png;base64,AA==');
 await drop(file('bulk.csv','a,b\n'.repeat(5000)),file('small.md','Hello'));assert(shown().includes('Large attachment'));press('ArrowDown');press('Enter');press('ArrowDown');press('Tab');
 assert.equal(cur().files[0].body,'a,b\na,b');assert.equal(cur().files[1].body,'Hello');
 ctrl('Enter');assert.equal(cur().job.steerFiles[0].length,2);
 await drop({name:'other.bin',type:'application/octet-stream',size:20});assert(shown().includes('Unsupported attachment'));press('k');
 let finish;
 const wait=drop({name:'slow.txt',type:'text/plain',size:1,text:()=>new Promise(fn=>finish=fn)});
 toggle();finish('x');await wait;assert(!cur().files?.length);toggle();assert(!cur().files?.length);
}
})()
`,c).then(()=>console.log('Plugins, MCP, sandbox, simulated JSON downloads, file drops, clipboard and restoration passed in both themes'))},650)
