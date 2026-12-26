// Scripted zexplore and filesystem adapters share one in-memory checkout.
// Only an explicit browser drop or clipboard image supplies non-fixture data.
const fileName=path=>path.replace(/\/$/,'').split('/').at(-1);
const fileKind=path=>path.endsWith('/')?'dir':/\.(png|jpe?g|gif|webp)$/i.test(path)?'image':/\.pdf$/i.test(path)?'pdf':
 /\.(rs|md|txt|csv|json|toml|swift|py|html|js|ts|css|log|xml|yaml|yml|go|sh|c|h|cpp|java|sql|ini|diff|patch|jsx|tsx|rb)$/i.test(path)?'text':'binary';
const fileGlyph=f=>f.symbol?'':({dir:'',image:'',pdf:'',binary:''})[f.kind]||
 (f.path.endsWith('.rs')?'':f.path.endsWith('.csv')?'':f.path.endsWith('.md')?'':'');
const attachmentTokens=files=>(files||[]).reduce((n,f)=>n+f.tokens,0);
const fileLabels=files=>files.map(f=>f.label).join(', ');
const fileNumber=n=>n.toLocaleString('en-US');
const fileCost=n=>'~'+fileNumber(n);
const tokenCost=(kind,body,bytes=0)=>kind==='image'?768:kind==='pdf'?Math.max(1100,Math.ceil(bytes/12)):estimated(body);
const fileSupported=(s,f)=>f.kind==='text'||f.kind==='image'&&profiles[choice(s)][2].includes('Images')||
 f.kind==='pdf'&&profiles[choice(s)][2].includes('PDF');
const fileId=f=>f.origin+'|'+f.label;
const fileLabel=(path,range)=>path+(range?':'+range[0]+(range[0]===range[1]?'':'-'+range[1]):'');
const csvExample=[
 '// Delimited report output','use std::io::{self, Write};','','pub struct CsvWriter<W: Write> {',
 '    output: W,','    delimiter: u8,','}','','impl<W: Write> CsvWriter<W> {',
 '    pub fn write_record(&mut self, fields: &[String])','        -> io::Result<()> {',
 '        for (i, field) in fields.iter().enumerate() {','            if i > 0 {',
 '                self.output.write_all(&[self.delimiter])?;','            }',
 '            let escaped = quote_field(field);','            self.output.write_all(escaped.as_bytes())?;',
 '        }','        self.output.write_all(b"\\n")','    }','}','','fn quote_field(value: &str) -> String {',
 '    let quote = value.contains(\',\') || value.contains(\'"\');','    if quote {',
 '        let escaped = value.replace(\'"\', "\\\"\\\"");','        format!("\\\"{}\\\"", escaped)','    } else {',
 '        value.to_owned()','    }','}'];
const sampleCode=(title,n)=>Array.from({length:n},(_,i)=>
 ['#[test]', 'fn '+title+'_'+String(Math.floor(i/6)+1).padStart(2,'0')+'() {','    let report = fixture("quoted_name");',
 '    let output = render(&report);','    assert_eq!(output.rows().count(), 24);','}'][i%6]).join('\n');
const csvRows=(n,tag)=>Array.from({length:n},(_,i)=>i?[i,tag+' '+i,'north',24+i,'confirmed'].join(','):'id,name,region,amount,status').join('\n');
function makeWorkspace(root){
 const rows=[];
 function add(path,body='',git='',recent=0,ignored=false){
  const kind=fileKind(path);
  rows.push({path,body,git,recent,kind,ignored,origin:'repo',version:1,root})
 }
 if(root==='~/dev/zterm'){
  add('src/terminal/glyphs.rs',sampleCode('glyph_width',78),'M',8);
  add('tests/terminal.rs',sampleCode('terminal_resize',48),'A',7);
  add('assets/font-grid.png','Font grid · 960 × 540','?',6)
 }else{
  add('src/report/csv.rs',csvExample.join('\n')+'\n\n'+sampleCode('csv_round_trip',72),'M',12);
  add('tests/export.rs',sampleCode('export_quoted',108),'M',11);
  add('src/report/json.rs',sampleCode('json_export',66),'',10);
  add('tests/fixtures/customers.csv',csvRows(960,'Customer'),'A',9);
  add('src/report/writer.rs',sampleCode('write_report',84),'',8);
  add('docs/export.md','# Export formats\n\nCSV and JSON preserve column order.\n\n## CSV\nQuote fields with commas or double quotes.\n\n## JSON\nExport one object per row.','M',7);
  add('assets/report.png','Report preview · 1440 × 900','?',6);
  add('docs/schema.pdf','Report schema · PDF · 4 pages','',5);
  add('docs/CSV guide.md','# CSV guide\nUse UTF-8 and keep the header.','',4);
  add('tests/csv_export.rs',sampleCode('csv_export',72),'',3);
  add('tests/fixtures/empty.csv','id,name,region,amount,status');
  add('tests/fixtures/reports.csv',csvRows(120,'Report'));
  add('src/report/mod.rs','pub mod csv;\npub mod json;\npub mod writer;');
  add('src/main.rs',sampleCode('cli',114));
  add('zrig-client/src/client.rs',sampleCode('client',72));
  add('zrig-terminal/src/client.rs',sampleCode('terminal',54));
  add('tests/client_test.rs',sampleCode('client_test',96));
  add('assets/export.bin','Binary fixture');
  add('target/debug/export.log',sampleCode('generated',72),'!',0,true);
  add('target/reports/output.csv',csvRows(200,'Generated'),'!',0,true);
  add('src/report/csv_backup.rs',sampleCode('backup',12),'!',0,true)
 }
 add('README.md','# '+fileName(root)+'\n\nRun cargo test to check this checkout.','',2);
 add('Cargo.toml','[package]\nname = "'+fileName(root)+'"\nversion = "0.1.0"','',1);
 // Never include denied material in either source, even with ignored files shown.
 const dirs=new Map();
 for(const f of rows){
  let prefix='';
  for(const part of f.path.split('/').slice(0,-1)){
   prefix+=part+'/';
   dirs.set(prefix,(dirs.get(prefix)??true)&&f.ignored)
  }
 }
 for(const [dir,ignored] of dirs)add(dir,'',ignored?'!':'',0,ignored);
 return rows
}
const demoCheckouts=new Map([defaultRoot,'~/dev/zterm'].map(root=>[root,makeWorkspace(root)]));
const demoSymbols=[['CsvWriter',4,7],['write_record',10,20],['quote_field',23,31],['csv_round_trip_01',33,38]];
function workspace(s){
 const repo=repository(s),root=current(s).root;
 if(!repo.tree){
  repo.tree=demoCheckouts.get(root)||[];repo.index=new Map(repo.tree.map(f=>[f.path,f]));repo.recent=[];repo.versions={};
  try{
   const prefs=JSON.parse(s.store?.getItem('zrig-picker-v1-'+s.identity+'-'+encodeURIComponent(root))||'{}');
   repo.limit=Number.isSafeInteger(prefs.limit)&&prefs.limit>0?prefs.limit:4000;
   for(const [path,v] of Object.entries(prefs.versions||{}))if(repo.index.has(path)&&Number.isSafeInteger(v)&&v>1)repo.versions[path]=v;
   if(Array.isArray(prefs.recent))repo.recent=prefs.recent.filter(p=>typeof p==='string')
  }catch{repo.limit=4000}
 }
 return repo
}
function rememberFile(s,file){
 const r=workspace(s),root=current(s).root;
 if(file&&file.origin==='repo')r.recent=[file.path,...r.recent.filter(p=>p!==file.path)].slice(0,20);
 try{s.store?.setItem('zrig-picker-v1-'+s.identity+'-'+encodeURIComponent(root),JSON.stringify({recent:r.recent,limit:r.limit,versions:r.versions}))}
 catch{s.fileNote='Preference kept for this run'}
}
function currentSource(s,path){
 if(path.startsWith('mcp/'))return extResources(s).find(f=>f.path===path)||null;
 const repo=workspace(s),f=s.indexOff?repo.tree.find(f=>f.path===path):repo.index.get(path);
 if(!f)return null;
 const version=repo.versions[path]||1;
 if(version===1)return f;
 return {...f,version,git:'M',body:f.body.replace(/^.*$/m,'// Revised by another agent · revision '+version)}
}
function snapshot(f,range=f.range){
 const lines=range?f.body.split('\n'):null;
 if(range&&(f.kind!=='text'||range[0]<1||range[0]>range[1]||range[1]>lines.length))return null;
 const body=range?lines.slice(range[0]-1,range[1]).join('\n'):f.body;
 return {path:f.path,origin:f.origin,label:fileLabel(f.path,range),kind:f.kind,version:f.version,
  range,body,tokens:tokenCost(f.kind,body,f.bytes),bytes:f.bytes,root:f.root,symbol:f.symbol}
}
function restoreFiles(s,v,list){
 return (Array.isArray(list)?list:[]).flatMap(item=>{
  if(typeof item==='string'){
   const f=demoCheckouts.get(v.root)?.find(x=>x.path===item);
   return f?[snapshot(f)]:[]
  }
  if(!item||typeof item.body!=='string'||typeof item.path!=='string'||typeof item.label!=='string'||!Number.isFinite(item.tokens))return [];
  return [{...item,verify:item.origin==='drop'}]
 })
}
function fileIssue(s,item){
 if(!fileSupported(s,item))return 'Unsupported by '+options[choice(s)].name;
 if(item.origin==='drop')return item.verify?'Local snapshot needs review':'';
 const f=currentSource(s,item.path);
 if(!f||f.root!==item.root)return 'File unavailable';
 if(item.accepted===f.version)return '';
 const latest=snapshot(f,item.range);
 return !latest||latest.body!==item.body||latest.version!==item.version?'File changed':''
}
function fuzzyPath(value,query){
 const path=value.toLowerCase(),q=query.toLowerCase(),base=fileName(path);
 if(!q)return {score:0,marks:[]};
 if(q.length>path.length)return null;
 // Prefer whole components and the start of a basename over its extension.
 let score=-Infinity,marks=[];
 for(let start=path.indexOf(q[0]);start!==-1;start=path.indexOf(q[0],start+1)){
  let i=start,weight=0;const candidates=[];
  for(const ch of q){
   const next=path.indexOf(ch,i);
   if(next<0)break;
   weight+=(next===i?9:0)-(next-i);
   if(!next||path[next-1]==='/')weight+=22;
   else if('-_'.includes(path[next-1]))weight+=8;
   candidates.push(next);i=next+1
  }
  if(candidates.length!==q.length)continue;
  if(i-start===q.length)weight+=100;
  if(weight>score){score=weight;marks=candidates}
 }
 if(!marks.length)return null;
 score+=path===q?2000:base===q?1200:base.split('.')[0]===q?800:base.startsWith(q)?500:base.includes(q)?250:0;
 return {score:score-path.length/10,marks}
}
function fileMatches(s){
 const r=workspace(s),p=s.picker;
 const m=/:(\d+)(?:-(\d+))?$/.exec(s.fileTerm);
 const range=m?[Number(m[1]),Number(m[2]||m[1])]:null;
 const q=m?s.fileTerm.slice(0,m.index):s.fileTerm,symbols=q.startsWith('#');
 // The index provides precomputed file rows and definitions. The scan
 // fallback walks the demo paths and has no symbol information.
 const sources=symbols?s.indexOff?[]:demoSymbols.flatMap(([symbol,a,b])=>{
  const file=currentSource(s,'src/report/csv.rs');
  return file?[{...file,symbol,range:[a,b]}]:[]
 }):(s.indexOff?[...r.tree].sort((a,b)=>a.path.localeCompare(b.path)):r.tree);
 const rows=[];
 for(const raw of (symbols||!q?sources:sources.concat(extResources(s)))){
  if(raw.ignored&&!p.ignored)continue;
  const exclusion=prefValue(current(s),'tools.exclude');
  if(exclusion==='Ignored + fixtures'&&raw.path.startsWith('tests/fixtures/')||exclusion==='Ignored + tests'&&raw.path.startsWith('tests/'))continue;
  if(p.dir&&(!raw.path.startsWith(p.dir)||raw.path===p.dir))continue;
  if(!q&&p.browse&&raw.path.slice(p.dir.length).replace(/\/$/,'').includes('/'))continue;
  const f=symbols?raw:currentSource(s,raw.path),name=f.symbol||f.path;
  const match=fuzzyPath(name,symbols?q.slice(1):q);
  if(!match)continue;
  const recent=r.recent.indexOf(f.path),value=snapshot(f,range||f.range);
  const rank=recent>=0?100-recent:f.recent;
  rows.push({...f,...match,range:range||f.range,value,score:match.score+(!q&&!p.browse?rank*100:rank/1000)})
 }
 return rows.sort((a,b)=>b.score-a.score||Number(a.kind!=='dir')-Number(b.kind!=='dir')||a.path.localeCompare(b.path))
}
function openFiles(s,mode='list'){
 s.overlay='files';s.fileTerm='';s.fileIndex=0;s.focus=-1;s.fileNote='';
 s.picker={mode,dir:'',ignored:false,browse:false,pick:0};workspace(s)
}
function focusFiles(s,index=0){
 s.fileIndex=Math.max(0,Math.min(index,fileMatches(s).length-1))
}
function insertReference(s,item){
 const v=current(s),lead=v.cursor&&!/\s/.test(v.draft[v.cursor-1])?' ':'';
 const ref=/[\s"]/.test(item.label)?JSON.stringify(item.label):item.label;
 replaceRange(v,v.cursor,v.cursor,lead+'@'+ref+' ');rememberFile(s,item);s.overlay='';if(s.picker.importing)nextImport(s)
}
function previewFile(s,f,mark=false){
 const p=s.picker;
 p.mode='preview';p.source=f;p.lines=f.body.split('\n').map(t=>t.replace(/\r$/,''));
 p.cursor=(f.range?.[1]||1)-1;
 p.anchor=f.range?f.range[0]-1:mark?p.cursor:null;
 p.offset=0;p.top=Math.max(0,p.cursor-8);s.fileNote=''
}
function attachFile(s,f,range=f.range,approved=false){
 const p=s.picker,v=current(s),item=snapshot(f,range);
 if(!item){s.fileNote='Invalid line range';return}
 if(item.kind==='dir'){s.fileNote='Enter references a directory';return}
 if(!fileSupported(s,item)){s.fileNote='Reference only · '+options[choice(s)].name;return}
 const idx=(v.files||[]).findIndex(a=>fileId(a)===fileId(item));
 if(idx>=0&&v.files[idx].body===item.body&&v.files[idx].version===item.version&&!v.files[idx].verify){
  s.fileNote='Already attached';if(p.importing)nextImport(s);return
 }
 if(!approved&&item.tokens>workspace(s).limit){
  p.pending={f,range,item,back:p.mode};p.mode='warning';p.pick=0;return
 }
 const files=[...(v.files||[])];
 if(idx<0)files.push(item);else files[idx]=item;
 v.files=files;rememberFile(s,item);s.fileNote=(idx<0?'Attached ':'Updated ')+files.length+' · '+fileCost(attachmentTokens(files))+' tokens';
 if(p.importing){nextImport(s);return}
 p.mode='list'
}
function nextImport(s){
 const p=s.picker,f=p.importing.shift();p.pending=null;
 if(!f){s.overlay='';s.notice='Draft · '+(current(s).files?.length||0)+' attached';return}
 s.overlay='files';p.mode='import';p.source=f;
 if(!fileSupported(s,f)){s.fileNote='Reference only';return}
 const old=current(s).files?.find(a=>a.origin==='drop'&&a.path===f.path&&!a.range);
 if(old&&old.body!==f.body){p.mode='redrop';p.pick=0;return}
 if(old&&old.body===f.body&&!old.verify){nextImport(s);return}
 attachFile(s,f)
}
function importFiles(s,files){
 if(!files.length||s.gate!=='open'||s.confirm||s.mode!=='chat'||s.overlay&&s.overlay!=='files')return;
 openFiles(s);s.picker.importing=files.slice();nextImport(s)
}
function reviewFiles(s,submit){
 const v=current(s),idx=(v.files||[]).findIndex(f=>fileIssue(s,f));
 if(idx<0)return false;
 openFiles(s,'review');s.picker.submit=submit;s.picker.attachment=idx;return true
}
function changeFixture(s){
 const repo=workspace(s),files=current(s).files||[];
 const path=files.find(f=>f.origin==='repo')?.path||repo.tree[0].path;
 repo.versions[path]=(repo.versions[path]||1)+1;
 rememberFile(s);s.notice='Changed · '+fileName(path)
}
const rangeOf=p=>p.anchor==null?null:[Math.min(p.anchor,p.cursor)+1,Math.max(p.anchor,p.cursor)+1];
const pickerKeys=['ArrowUp','ArrowDown','PageUp','PageDown','Home','End'];
function selectRow(k,n,index,page=7){
 const step={ArrowUp:-1,ArrowDown:1,PageUp:-page,PageDown:page,Home:-n,End:n}[k]||0;
 return Math.max(0,Math.min(n-1,index+step))
}
function pickerKey(s,k,key){
 const p=s.picker,v=current(s),repo=workspace(s),files=v.files||[],mode=p.mode;
 if(/^F(?:[1-9]|10)$/.test(k)||k==='prefix')return false;
 s.fileNote='';
 if(k==='Escape'){
  if(p.importing&&mode==='preview'&&p.pending){p.mode='warning';return true}
  if(p.importing){s.overlay='';p.importing=null;return true}
  if(mode==='warning')p.mode=p.pending.back;
  else if(['preview','limit'].includes(mode))p.mode='list';
  else s.overlay='';
  return true
 }
 if(mode==='limit'){
  if(k==='Backspace')p.number=p.number.slice(0,-1);
  if(k.startsWith('fileInput:'))p.number=k.slice(10).replace(/\D/g,'').slice(0,8);
  if(/^\d$/.test(k)&&p.number.length<8)p.number+=k;
  if(k==='Enter'&&+p.number>0){if(!quickPref(s,'context.attachment_warning',+p.number,'agent'))return true;rememberFile(s);p.mode='list'}
  return true
 }
 if(mode==='attachments'){
  if(k.startsWith('removeAt:')){p.pick=+k.slice(9);k='Delete'}
  if(k==='Delete'||k==='Backspace'){
   v.files=files.filter((_,i)=>i!==p.pick);
   if(!v.files.length)s.overlay='';
   p.pick=Math.max(0,Math.min(p.pick,v.files.length-1))
  }else if(k==='@'||k==='Enter')openFiles(s);
  else p.pick=selectRow(k,files.length,p.pick);
  return true
 }
 if(mode==='review'){
  if(!files[p.attachment]){s.overlay='';return true}
  const item=files[p.attachment],supported=fileSupported(s,item),live=item.origin==='repo'?currentSource(s,item.path):null;
  const fresh=live&&snapshot(live,item.range);
  if(k==='Delete'||k==='removeChanged'||k.toLowerCase()==='d'){
   v.files=files.filter(f=>f!==item);s.overlay='';s.notice='Attachment removed';return true
  }
  if(supported&&(k.toLowerCase()==='k'||k==='keepSnapshot'||fresh&&(k.toLowerCase()==='r'||k==='refreshSnapshot'))){
   const keep=k.toLowerCase()==='k'||k==='keepSnapshot';
   v.files=files.map(f=>f!==item?f:keep?{...item,verify:false,accepted:live?.version}:fresh);
   s.overlay='';key(p.submit)
  }
  return true
 }
 if(mode==='redrop'||mode==='import'){
  if(mode==='redrop'&&(k==='r'||k==='R'))attachFile(s,p.source);
  if(k==='k'||k==='K'){
   if(mode==='redrop')v.files=files.map(a=>a.origin==='drop'&&a.path===p.source.path?{...a,verify:false}:a);
   nextImport(s)
  }
  if(mode==='import'&&k==='Enter')insertReference(s,snapshot(p.source));
  return true
 }
 if(mode==='warning'){
  const {f,range,item}=p.pending;
  if(k.startsWith('warn:')){p.pick=+k.slice(5);k='Enter'}
  if(pickerKeys.includes(k))p.pick=selectRow(k,f.kind==='text'?3:2,p.pick);
  if(k==='Enter'){
   if(p.pick===0)insertReference(s,item);
   else if(p.pick===1&&f.kind==='text')previewFile(s,{...f,range},true);
   else attachFile(s,f,range,true)
  }
  return true
 }
 if(mode==='preview'){
  const f=p.source,isText=f.kind==='text';
  if(k===' '||k==='Space'){if(p.importing)p.mode='warning';else p.mode='list';return true}
  if(k.startsWith('line:')&&isText){p.cursor=+k.slice(5);if(p.anchor==null)p.anchor=p.cursor}
  if(pickerKeys.includes(k))p.cursor=selectRow(k,p.lines.length,p.cursor,11);
  if(k==='ArrowLeft'||k==='ArrowRight')p.offset=Math.max(0,Math.min(Math.max(0,p.lines[p.cursor].length-58),p.offset+(k==='ArrowLeft'?-20:20)));
  if(isText&&(k.toLowerCase()==='v'||k==='markLines'))p.anchor=p.anchor===null?p.cursor:null;
  if(isText&&k==='allLines')p.anchor=null;
  p.top=Math.min(Math.max(0,p.lines.length-12),Math.max(0,Math.min(p.cursor,Math.max(p.top,p.cursor-11))));
  const range=isText?rangeOf(p):null;
  if(k==='Tab')attachFile(s,f,range);
  if(k==='Enter')insertReference(s,snapshot(f,range));
  return true
 }
 const list=fileMatches(s);
 if(k.startsWith('chooseItem:')){s.fileIndex=+k.slice(11);k='Enter'}
 if(k.startsWith('selectFile:')){focusFiles(s,+k.slice(11));return true}
 const f=list[s.fileIndex];
 if(k==='!'||k==='revealIgnored'){p.ignored=!p.ignored;focusFiles(s);return true}
 if(k==='~'||k==='fileLimit'){p.mode='limit';p.number='';return true}
 if(k==='ArrowLeft'){
  p.dir=p.dir.replace(/[^/]+\/$/,'');p.browse=true;s.fileTerm='';focusFiles(s);return true
 }
 if(k==='ArrowRight'&&f){
  p.dir=f.kind==='dir'?f.path:f.path.slice(0,f.path.lastIndexOf('/')+1);
  p.browse=true;s.fileTerm='';focusFiles(s);return true
 }
 if(pickerKeys.includes(k)){s.fileIndex=selectRow(k,list.length,s.fileIndex);return true}
 if(k==='Tab'||k==='Enter'||k===' '||k==='Space'){
  if(!f)return true;
  if(!f.value){s.fileNote='Invalid line range';return true}
  if(k==='Enter')insertReference(s,f.value);
  else if(k==='Tab')attachFile(s,f);
  else if(f.kind==='dir')pickerKey(s,'ArrowRight',key);
  else previewFile(s,f);
  return true
 }
 if(k==='Backspace'&&!s.fileTerm){
  if(p.dir)pickerKey(s,'ArrowLeft',key);else s.overlay='';return true
 }
 if(k.startsWith('paste:'))k='fileInput:'+s.fileTerm+k.slice(6);
 if(k==='Backspace'||k.startsWith('fileInput:')||k.length===1){
  s.fileTerm=cleanText(k==='Backspace'?s.fileTerm.slice(0,-1):k.startsWith('fileInput:')?k.slice(10):s.fileTerm+k);
  focusFiles(s)
 }
 return true
}

// Render in the same 76 × 24 cells as the transcript and composer.
function drawFiles(s,{box,band,put,right,end,clip,line,frame,field,button,main,background}){
 const v=current(s),p=s.picker,r=workspace(s),files=v.files||[],count=files.length;
 const total=fileCost(attachmentTokens(files)),what=count+' attached · '+total+' tokens';
 const help=(x,key,action,color=dim)=>put(x,16,key,color,1,null,action);
 const back=()=>end(16,'Esc Back',dim,'Escape');
 const warning=(msg)=>put(5,14,clip(msg,65),amber,1);
 if(p.mode==='limit'){
  frame('Attachment warning','This agent · '+v.root,amber);
  put(6,8,'Warn before attaching more than this many tokens per file.',fg);
  put(6,10,'Current limit',dim);put(24,10,fileNumber(r.limit)+' tokens',sky);
  put(6,12,'New limit',dim);put(24,12,p.number,fg,1);put(24+p.number.length,12,' ',base,0,mint);
  put(6,14,'Estimates use local file data.',dim);if(+p.number>0)help(6,'Enter Save','Enter',mint);back();return
 }
 if(p.mode==='attachments'){
  frame('Draft attachments',what,purple);
  put(5,6,'Selected content',dim);end(6,'Tokens',dim);
  const start=Math.max(0,Math.min(p.pick-3,count-7));
  files.slice(start,start+7).forEach((f,i)=>{
   const id='removeAt:'+(start+i),y=7+i;
   line(y,start+i===p.pick,'');put(6,y,fileGlyph(f),sky);
   put(9,y,clip(f.label,44),fileIssue(s,f)?amber:fg);put(55,y,fileCost(f.tokens),dim);end(y,'× Remove',amber,id)
  });
  const selected=files[p.pick];if(selected&&fileIssue(s,selected))warning(fileIssue(s,selected));
  help(5,'↑ ↓ Choose','');help(20,'Del Remove','Delete',amber);help(36,'@ Add files','@',sky);back();return
 }
 if(['review','import','redrop'].includes(p.mode)){
  const review=p.mode==='review',f=review?files[p.attachment]:p.source;
  const issue=review?fileIssue(s,f):p.mode==='redrop'?'File changed':'Unsupported attachment';
  frame('Review attachment',options[choice(s)].name,amber);
  put(6,8,fileGlyph(f),sky);put(9,8,clip(f.label||f.path,59),fg,1);put(6,10,issue,amber,1);
  const fresh=review&&f.origin==='repo'&&currentSource(s,f.path);
  const updated=fresh&&snapshot(fresh,f.range);
  if(fileSupported(s,f)){
   put(6,12,clip(!review?'Use the dropped file or keep the attached copy.':updated?
    'Saved '+fileCost(f.tokens)+' tokens    Latest '+fileCost(updated.tokens)+' tokens':
    'Drop the current file again to refresh, or keep this copy.',62),dim);
   if(!review||updated)help(5,'R Refresh',review?'refreshSnapshot':'r',sky);
   help(20,'K Keep snapshot',review?'keepSnapshot':'k',mint);
   if(review)put(6,14,'Your choice continues the pending submission.',dim)
  }else{
   put(6,12,'This model cannot use that format. You can reference its path.',dim);
   if(!review){help(5,'Enter Reference','Enter',mint);help(25,'K Skip','k',dim)}
  }
  if(review)help(40,'D Remove','removeChanged',amber);end(16,'Esc Cancel',dim,'Escape');return
 }
 if(p.mode==='warning'){
  const f=p.pending.item;
  frame('Large attachment',fileCost(f.tokens)+' tokens',amber);
  put(6,7,clip(f.label,64),fg,1);put(6,8,'Warning limit  '+fileNumber(r.limit)+' tokens',dim);
  const choices=[['Reference only','Add the path to your prompt']];
  if(f.kind==='text')choices.push(['Select lines','Preview and mark a smaller range']);
  choices.push([f.range?'Attach range':'Attach entire file','Include '+fileCost(f.tokens)+' tokens']);
  choices.forEach(([title,note],i)=>{
   const y=10+i*2,id='warn:'+i,on=i===p.pick;
   line(y,on,id);put(7,y,title,on?sky:fg,1);put(30,y,note,dim)
  });
  help(5,'↑ ↓ Choose','');help(20,'Enter Apply','Enter',mint);back();return
 }
 if(p.mode==='preview'){
  main(true);for(let y=1;y<=18;y++)band(y,0,76,base);
  box(1,18,sky,night);put(4,1,' Preview ',sky,1,base);right(1,' '+clip(p.source.path,49)+' ',fg,1,base,'',71);
  const range=rangeOf(p),isText=p.source.kind==='text';
  const snap=snapshot(p.source,range),supported=fileSupported(s,p.source);
  put(5,2,range?(range[0]===range[1]?'Line '+range[0]:'Lines '+range.join('–')):isText?p.lines.length+' lines':p.source.kind.toUpperCase(),mint,1);
  end(2,supported?fileCost(snap.tokens)+' tokens':'Reference only',supported?dim:amber);
  if(isText){
   const top=Math.max(0,Math.min(p.top,p.lines.length-12));
   p.lines.slice(top,top+12).forEach((t,i)=>{
    const n=top+i+1,marked=range&&n>=range[0]&&n<=range[1],on=n-1===p.cursor;
    const y=i+4;band(y,4,68,on?cursorBG:marked?pine:night,'line:'+(n-1));
    put(4,y,on?'❯':' ',sky,1);right(y,String(n).slice(-5),marked?mint:on?sky:dim,on,null,'',10);
    put(11,y,'│',marked?mint:rule);put(13,y,clip(t.slice(p.offset),58),marked?mint:on?sky:fg,on)
   });
   put(5,16,'↑ ↓ Move   ← → Pan   PgUp PgDn',dim);
   end(16,range?'V Clear range':'V Mark lines',purple,'markLines')
  }else{
   put(6,7,fileGlyph(p.source),sky);put(9,7,clip(p.source.path,58),fg,1);
   put(9,9,p.source.origin==='drop'?fileNumber(p.source.bytes)+' bytes':clip(p.source.body,55),dim)
  }
  put(5,17,'Enter Reference',mint,1,null,'Enter');if(supported)put(26,17,'Tab Attach',sky,1,null,'Tab');
  end(17,'Esc Back',dim,'Escape');return
 }
 background();
 for(let y=6;y<=18;y++)band(y,0,76,base);
 box(6,18,sky,night);
 const symbols=s.fileTerm.startsWith('#'),list=fileMatches(s),f=list[s.fileIndex];
 const start=Math.max(0,Math.min(s.fileIndex-3,list.length-7));
 put(4,6,symbols?' @  Symbols ':' @  Files ',sky,1,base);
 right(6,' '+(s.indexOff?'Filesystem':'zexplore')+' · '+clip(p.dir||v.root,30)+' ',dim,0,base,'toggleIndex',72);
 put(5,7,'',sky);const text='@'+s.fileTerm.slice(-37);put(8,7,text,fg,1);
 if(!s.fileTerm)put(11,7,'File, #symbol or mcp/ resource',dim);
 put(8+text.length,7,' ',base,0,sky);end(7,list.length>7?(start+1)+'–'+(start+7)+' / '+list.length:list.length+(list.length===1?' match':' matches'));
 put(7,8,!s.fileTerm&&!p.browse?'Recent & modified':symbols?'Definition':'Path',dim);
 put(53,8,'Git',dim);end(8,'Tokens');
 list.slice(start,start+7).forEach((row,i)=>{
  const idx=i+start,y=i+9,on=idx===s.fileIndex;
  const checked=row.value&&files.some(a=>fileId(a)===fileId(row.value)||!row.range&&a.origin===row.origin&&a.path===row.path);
  line(y,on,'selectFile:'+idx);put(5,y,checked?'✓':' ',mint,1);
  put(7,y,fileGlyph(row),row.kind==='dir'?amber:row.symbol?purple:sky,1);
  const label=row.symbol||row.path,t=clip(label,42),dir=row.symbol?0:row.path.lastIndexOf('/')+1;
  put(10,y,t,on?fg:dim);
  if(dir<t.length)put(10+dir,y,t.slice(dir),on?sky:fg,on);
  if(row.symbol)put(11+t.length,y,clip(fileName(row.path)+':'+row.range[0],40-t.length),dim);
  for(const n of row.marks)if(n<t.length)put(10+n,y,t[n],on?base:mint,1,on?mint:pine);
  put(54,y,row.git||'·',row.git==='M'?amber:row.git==='A'?mint:dim);
  const cost=row.kind==='dir'?'→':!row.value?'Bad range':fileSupported(s,row)?fileCost(row.value.tokens):'Ref only';
  end(y,cost,row.kind==='dir'?sky:!row.value||!fileSupported(s,row)||row.value.tokens>r.limit?amber:dim)
 });
 if(!list.length)put(6,11,symbols&&s.indexOff?'Symbols need zexplore. Enable the index to search definitions.':'No matching files.',dim);
 const msg=s.fileNote||(f&&!f.value?'Invalid line range':f&&f.kind!=='dir'&&!fileSupported(s,f)?'Reference only':what);
 band(16,4,68,navy);
 put(5,16,clip(msg,32),s.fileNote||msg!==what?amber:mint,1,null,'attachments');
 put(39,16,p.ignored?'! Hide ignored':'! Show ignored',dim,0,null,'revealIgnored');
 end(16,'~ '+fileNumber(r.limit)+' limit',dim,'fileLimit');
 put(5,17,'Enter Ref',mint,1,null,'Enter');
 if(f?.kind==='dir')put(17,17,'→ Open',sky,1,null,'ArrowRight');
 else if(f?.value&&fileSupported(s,f))put(17,17,'Tab Attach',sky,1,null,'Tab');
 put(30,17,'Space Preview',purple,1,null,'Space');put(46,17,'← → Browse',dim);end(17,'Esc Draft',dim,'Escape')
}
function attachmentStrip(s,v,y,{band,put,right,clip}){
 const files=v.files;
 if(!files?.length)return;
 const issue=files.some(f=>fileIssue(s,f));
 band(y,2,72,navy,'attachments');
 if(y===19&&!s.min){put(2,y,'╭',mint);put(73,y,'╮',mint)}
 put(3,y,'',purple,1);let x=5;
 for(let i=0;i<files.length;i++){
  const f=files[i],name=clip(fileName(f.label),22);
  if(i>1||x+name.length>42){put(x,y,'+'+(files.length-i)+' more',sky,1);break}
  x=put(x,y,name,fileIssue(s,f)?amber:purple,1)+2
 }
 right(y,clip((issue?'! ':'')+fileCost(attachmentTokens(files)),12),issue?amber:dim,0,null,'attachments',61);
 right(y,'× Remove',dim,0,null,'removeFile',72)
}
