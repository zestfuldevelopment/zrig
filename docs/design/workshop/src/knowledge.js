// A local, deterministic context selector. All project paths are fixtures.
const knowledgeNames={skills:'Skills',skill:'Activate a skill',instructions:'Instructions',init:'Initialize instructions',memory:'Memory',remember:'Save a memory',forget:'Forget a memory'};
const kbScope=['This agent in repo','This repository','My default','This session'];
const kbKinds=['instructions','skills','memory'];
const kbTitle=k=>k==='memory'?'Memory':knowledgeNames[k];
const kbDate=()=>new Date().toISOString().slice(0,10);
const kbSecret=t=>/(?:password|passphrase|secret|api[ _-]?key|access[ _-]?token|private key|bearer\s+|authorization:|sk-[\w-]{10}|gh[pousr]_|AKIA[A-Z0-9]{16}|[a-z]+:\/\/[^\s/]+:[^\s/]+@|[\w+\/-]{44,})/i.test(t);
const kbWord=t=>[...new Set((t.toLowerCase().match(/[a-z0-9]+/g)||[]).filter(w=>w.length>2&&!['the','for','use','and','with','this','that','our','from','are','always','before','when','you'].includes(w)).map(w=>w.replace(/s$/,'')))];
function kbRegister(){
 for(const [k,n] of Object.entries(knowledgeNames)){
  argumentProviders[k]={label:n,verb:'Open',freeText:k!=='skill',empty:'No matching skills.',
   suggest:(s,q)=>k==='skill'?[...kbSources(s).skills.map(a=>({name:a.id,note:a.desc,search:a.name})),{name:'create',note:'Draft a skill from the current work.'}]:[{name:q||n,value:q,note:k==='remember'?'Review the text and scope before saving.':'Open '+n.toLowerCase()+' with a filter.'}],
   run:(s,a)=>kbOpen(s,k,a.value??a.name)}
 }
 pref('Memory','memory.mode','Memory mode',['Suggest','Automatic','Off'],'Suggest','Suggestions require review. Automatic saves explicit preferences.','private remember learning','saru','!');
 pref('Skills','skills.auto','Automatic skills',toggleValues,true,'Select relevant trusted skills for the current task.','match','saru');
 for(const [i,k] of kbKinds.entries())pref('Context','context.'+k+'_budget',kbTitle(k)+' budget',[1,99999],[1600,900,400][i],'Estimated tokens. Required instructions are never truncated.','context tokens budget','saru')
}
function kbCommands(s){
 const out=Object.entries(knowledgeNames).map(([k,n])=>[n,k,'','guidance '+(k==='instructions'?'agents.md rules':'')]);
 if(!s.slash&&s.term.trim().length>1)for(const a of kbSources(s).skills)if(a.name.toLowerCase().includes(s.term.toLowerCase())||a.id.includes(s.term.toLowerCase()))out.push([a.name.slice(0,28),'skill '+a.id,'Skill',a.id]);
 return out
}
function kbStorageKey(s,v,i){return ['agent-'+s.identity+'-'+prefSlug(v),'repo-'+prefSlug(v),'user','session'][i]}
function kbStore(s,v,i){
 const name='zrig-knowledge-'+kbStorageKey(s,v,i)+'.md',session=i===3;
 const io=s.store?.knowledge||s.memoryPrefs.knowledge;
 const raw=session?v.kbLocal||'':io.read(name);
 const data={items:[],audit:[]};
 if(raw){
  const rows=raw.split('\n');
  if(rows.shift()!=='# zrig workshop')throw Error('Unknown memory format');
  for(const row of rows){
   if(row.startsWith('<!-- '))data.audit=JSON.parse(row.slice(5,-4));
   else if(row.startsWith('## '))data.items.push({...JSON.parse(row.slice(3)),text:''});
   else if(data.items.length)data.items.at(-1).text+=row.slice(2)+'\n'
  }
  for(const a of data.items)a.text=a.text.trimEnd()
 }
 return {data,save(){
  const text=['# zrig workshop','<!-- '+JSON.stringify(data.audit)+' -->',...data.items.flatMap(({text,...meta})=>['## '+JSON.stringify(meta),...text.split('\n').map(l=>'> '+l)])].join('\n');
  if(session)v.kbLocal=text;else io.write(name,text,raw)
 }}
}
function kbSave(s,a,op='Saved',v=current(s)){
 if(a.kind==='memory'&&prefValue(v,'memory.mode')==='Off')throw Error('Memory is off for this session.');
 if(kbSecret(a.text))throw Error('Possible credential · Remove it before saving.');
 const {data,save}=kbStore(s,v,a.scope);
 const old=data.items.find(r=>r.id===a.id);
 if(a.revision!==undefined&&old?.revision!==a.revision)throw Error('Entry changed · Reopen and review.');
 const item={...a,actor:s.identity,date:kbDate(),revision:Date.now()};
 if(op==='Forgot')Object.assign(item,{text:'',name:'',deleted:true});
 data.items=data.items.filter(r=>r.id!==item.id);data.items.push(item);
 data.audit.unshift({op,id:item.id,actor:s.identity,date:item.date,kind:a.kind});save()
}
function kbSources(s,v=current(s)){
 const root=prefSlug(v),csv=root==='zrig',mode=prefValue(v,'memory.mode'),audit=[],saved=[],issues=[];
 for(const scope of [3,0,1,2])try{
  const {data}=kbStore(s,v,scope);
  saved.push(...data.items.map(a=>({...a,scope})));audit.push(...data.audit.map(a=>({...a,scope})))
 }catch{issues.push('Storage unavailable · '+kbScope[scope])}
 const items=saved.filter(a=>!a.deleted);
 const entry=(kind,id,name,text,scope,extra={})=>({kind,id,name,text,scope,...extra});
 const memory=mode==='Off'?[]:[
  ...(csv?[entry('memory','csv','CSV fixture location','CSV edge cases live in tests/fixtures/reports/.',0),entry('memory','win','Windows test runner','Use winbuilder for Windows testing.',1),entry('memory','old','Old build command','Use cargo xtest to build the legacy tests.',1,{stale:true})]:[]),
  entry('memory','diff','Prefer concise diffs','Keep patch explanations concise.',2)
 ].filter(a=>!saved.some(b=>a.id===b.id)).concat(items.filter(a=>a.kind==='memory'));
 const instructions=[
  entry('instructions','personal','Personal defaults','Explain key decisions. Prefer concise diffs.',2,{path:'~/.zrig/AGENTS.md'}),
  entry('instructions','root','Project rules','Run the workspace tests before committing. Preserve existing APIs.',1,{path:'AGENTS.md'}),
  ...(csv?[entry('instructions','nested','Report tests','Run the CSV suite before the full workspace tests.',1,{path:'src/report/AGENTS.md'})]:[]),
  ...['CLAUDE','GEMINI'].map(n=>entry('instructions',n,n+'.md',n==='CLAUDE'?'Run only the CSV tests.':'Review CSV fixtures before changing the parser.',1,{path:n+'.md',legacy:true}))
 ].map(a=>items.find(b=>b.id===a.id&&b.kind==='instructions')||a);
 const skill=(id,name,src,match,text,scope=1)=>entry('skills',id,name,text,scope,{src,match,desc:text.split('\n')[0]});
 const skills=[skill('release','Prepare a release','Personal','release','Review the changelog and package versions.\nRun release checks before publishing.',2),
 ...(csv?[skill('review-exports','Review exports','Repository','csv export quoting','Review CSV quoting, column order and regression coverage.\nCheck embedded quotes, commas and newlines.\nCompare the CSV and JSON headers.')]:[]),
 ...(prefValue(v,'plugins.cargo.enabled')?[skill('rust-checks','Run Rust checks','Cargo plugin','cargo rust','Check formatting and run the relevant Rust tests.')]:[]),
 skill('changelog','Write a changelog','Built-in','changelog','Summarize changes by user impact.',2),
 skill('repo.release','Prepare a release','Repository','release','Verify the package manifest and the release tag.'),
 ...items.filter(a=>a.kind==='skills')];
 for(const a of skills){
  a.path=(a.scope===2?'~/':'')+'.zrig/skills/'+a.id+'/SKILL.md';
  a.trusted=!(a.id==='repo.release'||s.first&&a.src==='Repository'||v.kbUpdate===a.id)||v.kbTrust?.[a.id];
  a.disabled=items.find(b=>b.kind==='disable'&&b.id==='off-'+a.id)?.text==='off';
  if(a.id==='review-exports'&&v.kbUpdated)a.text+='\nVerify CRLF line endings.'
 }
 return {skills,instructions,memory,audit,issues}
}
function kbPlan(s,v=current(s),role=''){
 const src=kbSources(s,v),q=v.kbQuery??v.turns.at(-1)?.[0]??'',words=new Set(kbWord(q+' '+(role==='Test'?'csv tests':role==='Review'?'diff':'')));
 const report=/csv|export|src\/report/i.test(q);
 const seen=new Set(),used={},warnings=[...src.issues],rows={};
 for(const k of kbKinds){
  let n=0;
  const cap=prefValue(v,'context.'+k+'_budget');
  const list=src[k].map(a=>{
   const tokens=estimated(a.text),hits=kbWord(k==='skills'?a.match:a.text+' '+a.name).filter(w=>words.has(w));
   let reason='',state='',score=hits.length;
   if(k==='instructions'){
    if(a.legacy&&!a.adopted){state='Detected';reason='Review before adopting into the project instructions.'}
    else if(a.id==='nested'&&!report){state='Available';reason='Applies under src/report/ only.'}
    else reason=a.id==='nested'?'Working under src/report/.':a.path+' applies to this project.'
   }else if(k==='skills'){
    const manual=v.kbPin?.includes(a.id);
    if(!a.trusted)state='Review';
    else if(a.disabled||v.kbStop?.includes(a.id))state='Disabled';
    else if(role==='Test'&&!/rust|review-exports/.test(a.id))state='Excluded';
    else if(manual){score=100;reason='Selected explicitly for this task.'}
    else if(!score||!prefValue(v,'skills.auto'))state='On demand';
    else reason='Selected for '+hits.join(', ')+'.';
    if(!reason)reason=a.desc
   }else if(a.stale){state='Stale';reason='Review this old entry before reuse.'}
   else if(!score||role&&a.scope===0)state='Available';
   else reason='Matched '+hits.join(', ')+'.';
   return {...a,reason,state,tokens,score}
  });
  for(const a of [...list].sort((a,b)=>b.score-a.score)){
   if(a.state)continue;
   const key=a.text.trim().toLowerCase();
   if(seen.has(key)){a.state='Duplicate';a.reason='Already included from another source.';continue}
   if(k!=='instructions'&&n+a.tokens>cap){a.state='Omitted';a.reason='Over the '+cap+' token budget.';continue}
   seen.add(key);n+=a.tokens;a.state=k==='skills'?'Active':'In use';a.used=true
  }
  if(n>cap)warnings.push('Required instructions exceed budget · Kept in full');
  if(list.some(a=>a.state==='Omitted'))warnings.push(kbTitle(k)+' omitted · Budget reached');
  rows[k]=list;used[k]=n
 }
 const rules=rows.instructions.filter(a=>a.used).map(a=>a.text).join(' ');
 if(/only the CSV tests/i.test(rules)&&/workspace tests/i.test(rules))warnings.unshift('Conflict · CSV only vs workspace tests. Review instructions.');
 return {...rows,used,warnings,audit:src.audit,report}
}
function kbTurn(s,v,text){
 v.kbQuery=text;
 const p=kbPlan(s,v),active=p.skills.filter(a=>a.used);
 (v.kbEvents??={})[v.turns.length]=active.map(a=>a.name).join(' · ');
 const mode=prefValue(v,'memory.mode');
 if(mode!=='Off'){
  for(const a of p.memory.filter(a=>a.used))try{
   const db=kbStore(s,v,a.scope),r=db.data.items.find(b=>b.id===a.id);
   if(r&&r.last!==kbDate()){r.last=kbDate();db.save()}
   (v.kbLast??={})[a.id]=kbDate()
  }catch{}
  if(/^(?:i prefer |always |we always |we use )/i.test(text.trim())&&!kbSecret(text)&&!p.memory.some(a=>a.text===text)){
   const item=kbMemory(text,'User preference');
   if(mode==='Automatic')try{kbSave(s,item,'Auto saved',v);s.notice='Preference saved · /memory'}catch{v.kbSuggestion=item}
   else v.kbSuggestion=item
  }
 }
 v.kbWarning=p.warnings[0]
}
function kbMemory(text,origin='Explicit request'){
 return {kind:'memory',id:'m-'+Date.now().toString(36),name:flatText(text).slice(0,25),text,scope:0,origin}
}
function kbOpen(s,k,arg='',role=''){
 const v=current(s);
 if(['approve','ask'].includes(s.overlay))s.waiting=s.overlay;
 s.overlay='knowledge';s.mode='chat';s.focus=-1;
 const kind=({skill:'skills',init:'instructions',forget:'memory',remember:'memory'})[k]||k;
 const p=s.kb={kind,page:'list',filter:0,pick:0,q:arg,role,msg:'',scroll:0};
 if(k==='usage'){p.page='usage';p.q='';return}
 if(k==='remember'){
  p.q='';p.newMemory=true;p.a=kbMemory(arg);p.page='scope';if(!arg)kbEdit(s,p.a);return
 }
 if(k==='skill'){
  p.q='';
  if(arg==='create'){
   const prior=v.turns.at(-1),task=prior?.[0]||'Check the current change';
   kbEdit(s,{kind:'skills',id:'workflow-'+Date.now().toString(36),name:'',text:'Review '+flatText(task).slice(0,42)+'\nReproduce the problem.\n'+(prior?flatText(prior[1]).slice(0,180):'Verify the outcome.')+'\nRun the regression tests.',scope:0});return
  }
  const a=kbPlan(s).skills.find(a=>a.id===arg);
  if(a){p.a=a;p.page='detail';kbUse(s)}
 }
 if(k==='init'){
  p.q='';const a=kbPlan(s).instructions[1];kbEdit(s,a);setDraft(p.doc,a.text+'\nRun cargo test before submitting changes.');return
 }
 if(k==='forget'){p.forget=true;if(kbList(s).length===1){p.a=kbList(s)[0];p.page='delete'}}
}
function kbEdit(s,a){
 const p=s.kb;p.page='edit';p.a=a;p.doc={};setDraft(p.doc,a.text);p.scroll=0
}
function kbList(s){
 const p=s.kb,plan=kbPlan(s),q=p.q.toLowerCase().trim();
 return plan[p.kind].filter(a=>(!p.filter||(p.filter===1?a.used:!a.used))&&[a.name,a.path,a.id,a.text].join(' ').toLowerCase().includes(q))
}
function kbUse(s){
 const p=s.kb,v=current(s),a=p.a;
 if(!a.trusted){p.page='trust';return}
 if(a.disabled){p.msg='Disabled · D to change scope';return}
 v.kbPin=[...new Set([...(v.kbPin||[]),a.id])];v.kbStop=v.kbStop?.filter(id=>id!==a.id);
 const active=kbPlan(s).skills.find(x=>x.id===a.id);
 if(!active?.used){p.msg=active?.reason||'Unavailable';return}
 s.notice='Skill active · '+a.name;s.overlay=''
}
function kbFinish(s,msg){
 const p=s.kb;
 p.page='list';p.q='';p.pick=p.filter=p.scroll=0;p.msg=msg;p.forget=false;p.newMemory=false;
 current(s).kbWarning=kbPlan(s).warnings[0]
}
function kbKey(s,k){
 const p=s.kb,v=current(s),a=p.a,page=p.page,ch=k.length===1?k.toLowerCase():k;
 p.msg='';
 if(k==='Escape'){
  if(page==='usage'){s.overlay=p.role?'workers':'usage';return}
  if(page==='list'||p.direct&&page==='scope'){s.overlay='';return}
  if(page==='diff'){p.page='edit';return}
  if(page==='file'||page==='support'){p.page='detail';p.scroll=0;return}
  p.page='list';p.scroll=0;return
 }
 try{
  if(page==='usage'){
   if(!p.role&&['1','2','3'].includes(k))kbOpen(s,kbKinds[+k-1]);
   if(ch==='b'&&!p.role)openSettings(s,'budget');
   if(ch==='p'&&p.role){kbOpen(s,'remember','Use the Linux runner for CSV regression tests.');s.kb.a.origin=p.role+' proposal · Parent review'}
   return
  }
  if(page==='edit'){
   const d=p.doc;
   if(k==='kbSave'||k==='Enter'&&a.kind==='memory'){
    const text=d.draft.trim();if(!text)throw Error('Enter some text.');
    if(kbSecret(text))throw Error('Possible credential · Remove it before saving.');
    p.text=text;p.scroll=0;
    if(a.kind==='memory'&&(p.newMemory||!a.name)){p.a={...a,name:flatText(text).slice(0,25),text};p.page='scope';p.pick=0}
    else p.page='diff';
    return
   }
   if(k==='ArrowUp'||k==='ArrowDown')vertical(d,63,k==='ArrowUp'?-1:1);
   else if(!editText(d,k==='Enter'?'newline':k,true)&&k.length===1)replaceRange(d,d.cursor,d.cursor,k);
   return
  }
  if(page==='scope'||page==='disable'){
   if(k.startsWith('kbRow:')){p.pick=+k.slice(6);k='Enter'}
   p.pick=selectRow(k,4,p.pick);
   if(page==='scope'&&ch==='e'){kbEdit(s,a);return}
   if(k==='Enter'){
    if(page==='disable'){
     kbSave(s,{kind:'disable',id:'off-'+a.id,scope:p.pick,text:a.disabled?'on':'off'});
     v.kbPin=v.kbPin?.filter(id=>id!==a.id);kbFinish(s,'✓ Skill preference changed');return
    }
    kbSave(s,{...a,scope:p.pick});delete v.kbSuggestion;kbFinish(s,'✓ Saved · '+kbScope[p.pick])
   }
   return
  }
  if(['diff','delete','trust'].includes(page)&&ch==='y'){
   if(page==='trust'){
    (v.kbTrust??={})[a.id]=true;
    if(v.kbUpdate===a.id){v.kbUpdated=true;delete v.kbUpdate}
    p.a={...a,trusted:true};kbUse(s);return
   }
   if(page==='delete'){kbSave(s,a,'Forgot');kbFinish(s,'✓ Forgotten · Prior transcripts unchanged');return}
   const item={...a,text:p.text};for(const key of ['used','reason','state','tokens','score'])delete item[key];
   if(a.kind==='skills'){item.name=p.text.split('\n')[0].slice(0,28);item.desc=item.name;item.match=item.name;item.src='Personal';item.scope=2}
   if(a.kind==='memory'){item.name=flatText(p.text).slice(0,25);item.stale=false}
   if(a.legacy)item.adopted=true;
   kbSave(s,item,'Reviewed');kbFinish(s,'✓ Saved · Workshop copy');return
  }
  if(page==='detail'){
   if(ch==='e'&&a.kind!=='skills'){kbEdit(s,a);return}
   if(k==='Delete'&&a.kind==='memory'){p.page='delete';return}
   if(ch==='u'&&a.kind==='skills'){kbUse(s);return}
   if(ch==='d'&&a.kind==='skills'){p.page='disable';p.pick=3;return}
   if(ch==='f'&&a.kind==='skills'){p.page='support';p.scroll=0;return}
   if(ch==='a'&&a.legacy){kbEdit(s,a);p.text=a.text;p.page='diff';return}
   if(ch==='s'&&a.kind==='memory'){
    const root=kbPlan(s).instructions[1];kbEdit(s,root);p.text=root.text+'\n'+a.text;setDraft(p.doc,p.text);p.page='diff';return
   }
   if(k==='Enter'){p.page='file';p.scroll=0;return}
  }
  if(page!=='list'){
   p.scroll=selectRow(k,Math.max(1,kbLines(s).length-7),p.scroll,8);return
  }
  const rows=kbList(s);
  if(k.startsWith('kbRow:')){p.pick=+k.slice(6);k='Enter'}
  if(k==='Tab'){p.filter=(p.filter+1)%3;p.pick=0;return}
  if(k==='+'&&p.kind==='memory'){kbOpen(s,'remember');return}
  if(k==='+'&&p.kind==='skills'){kbOpen(s,'skill','create');return}
  if(k==='!'&&p.kind==='memory'){p.page='audit';return}
  if(k==='!'&&p.kind==='instructions'){p.page='merged';return}
  if(k==='~'&&p.kind==='memory'){openSettings(s,'memory.mode');return}
  if(k==='Enter'||k==='Space'||k===' '||k==='Delete'||['U','D','E'].includes(k)){
   if(!rows[p.pick])return;
   p.a=rows[p.pick];p.page=p.kind==='memory'&&(p.forget||k==='Delete')?'delete':'detail';
   if(['U','D','E'].includes(k)&&!p.forget)kbKey(s,k);
   return
  }
  if(k.length===1||k==='Backspace'||k.startsWith('paste:')||k.startsWith('kbInput:')){
   p.q=(k==='Backspace'?p.q.slice(0,-1):k.startsWith('kbInput:')?k.slice(8):p.q+(k.startsWith('paste:')?k.slice(6):k)).slice(0,32);p.pick=0;return
  }
  p.pick=selectRow(k,rows.length,p.pick,5)
 }catch(e){p.msg=e.message}
}
function kbLines(s){
 const {page,a,text}=s.kb,plan=kbPlan(s);
 let body='';
 if(page==='merged')body=plan.instructions.filter(r=>r.used).map(r=>r.path+'\n'+r.text).join('\n\n');
 else if(page==='audit')body=plan.audit.map(r=>r.date+'  '+r.actor+'  '+r.op+'  '+r.id).join('\n')||'No changes yet.';
 else if(page==='diff')body=(a.legacy||!a.name?'':'− '+a.text.replaceAll('\n','\n− ')+'\n')+'+ '+text.replaceAll('\n','\n+ ');
 else if(page==='support')body='references/checklist.md · Loaded on request\n\nReview changed paths and test evidence.\nHelper scripts require the normal sandbox and approval checks.';
 else if(a)body=a.kind==='skills'?'---\nname: '+a.id+'\ndescription: '+a.desc+'\n---\n'+a.text:a.text;
 return body.split('\n').flatMap(l=>flatText(l).match(/.{1,64}/g)||[''])
}
function kbDraw(s,{frame,field,line,put,end,band,clip}){
 const p=s.kb,{page,kind,a,role}=p,v=current(s),plan=kbPlan(s,v,role),who=s.identity+' · '+v.root;
 const label=kbTitle(kind),cost=n=>'~'+fileNumber(n)+' tokens';
 const note=(t,c=fg)=>{band(14,4,68,navy);put(5,14,clip(flatText(t||''),65),c,1)};
 const key=(x,t,k,c=sky)=>put(x,16,t,c,1,null,k);
 const scope=a=>a.src||kbScope[a.scope];
 const row=(y,name,val)=>{put(5,y,name,dim);put(19,y,clip(flatText(String(val)),50),fg)};
 if(page==='list'){
  const list=kbList(s),i=Math.min(p.pick,Math.max(0,list.length-1)),sel=list[i],start=Math.max(0,Math.min(i-2,list.length-5));
  frame(p.forget?'Forget a memory':label,who,sky);
  field(p.q.slice(-32),'Find '+label.toLowerCase()+'…',['All','In use','Other'][p.filter]+' · '+list.length);
  list.slice(start,start+5).forEach((r,j)=>{
   const y=8+j,on=i===j;line(y,on,'kbRow:'+(start+j));put(7,y,clip(r.name,25),on?sky:fg,on);
   put(34,y,clip(r.path&&kind==='instructions'?r.path:scope(r),23),dim);
   end(y,r.state,r.used?mint:['Review','Omitted','Stale'].includes(r.state)?amber:dim)
  });
  if(!list.length)put(6,9,kind==='memory'&&prefValue(v,'memory.mode')==='Off'?'Memory off · ~ Settings':'No matches. Try a different filter.',dim);
  if(sel)put(6,13,clip(flatText(sel.text),64),purple);
  note(p.msg||plan.warnings[0]||sel?.reason||cost(plan.used[kind])+' in context',p.msg||plan.warnings.length?amber:fg);
  key(5,p.forget?'Enter Review':'Enter Inspect','Enter',mint);key(20,'Space Why','Space');key(32,'Tab Filter','Tab',purple);
  if(kind==='skills'){key(44,'U Use','U');key(51,'+ Create','+')}
  if(kind==='memory'){key(44,'+ Add','+');key(51,'! Log','!');key(58,'~','~')}
  if(kind==='instructions')key(45,'! Combined','!')
 }else if(page==='usage'){
  frame(role?role+'  /  Context':'F6  Guidance',who,sky);
  put(6,7,'Source',dim);put(29,7,'Available',dim);put(43,7,'In use',dim);end(7,'Est. tokens');
  let total=0;
  kbKinds.forEach((k,i)=>{const y=i+9;put(6,y,(i+1)+'  '+kbTitle(k),sky,1,null,String(i+1));put(32,y,String(plan[k].length),fg);put(45,y,String(plan[k].filter(x=>x.used).length),mint);end(y,cost(plan.used[k]),fg);total+=plan.used[k]});
  put(6,13,'Guidance total',mint,1);end(13,cost(total),mint);
  note(plan.warnings[0]||'MCP usage is separate. Estimates use four characters per token.',plan.warnings.length?amber:dim);
  if(role)key(5,'P Propose memory','p');else{put(5,16,'1–3 Inspect',mint,1);key(23,'B Budgets','b')}
 }else if(page==='scope'||page==='disable'){
  frame(page==='scope'?'Remember this?':a.disabled||a.state==='Disabled'?'Enable skill?':'Disable skill?',who,purple);
  put(5,7,clip(flatText(page==='scope'?a.text:a.name),65),fg,1);
  kbScope.forEach((n,i)=>{line(9+i,p.pick===i,'kbRow:'+i);put(7,9+i,n,i===p.pick?sky:fg,1);put(31,9+i,[s.identity+' in '+v.root,'My agents in '+v.root,'All my repositories and agents','Until this session ends'][i],dim)});
  note('No project file changes. Review before sharing more broadly.');
  key(5,'Enter Save','Enter',mint);if(page==='scope')key(21,'E Edit','e');
 }else if(page==='edit'){
  frame('Edit '+kbTitle(a.kind),a.path||'Local draft',sky);
  const d=p.doc,l=draftLayout(d,63),top=Math.max(0,l.line-7);
  l.rows.slice(top,top+8).forEach((r,i)=>{put(5,6+i,r.text,fg);if(top+i===l.line)put(5+l.x,6+i,r.text[l.x]||' ',base,0,mint)});
  note('Workshop copy · No real project files are edited.',dim);
  key(5,a.kind==='memory'?'Enter Review':'Ctrl+X Review','kbSave',mint)
 }else if(page==='detail'){
  frame(clip(a.name,32),kbTitle(a.kind)+' · '+a.state,sky);
  put(5,6,clip(a.path||scope(a),45),sky);end(6,cost(a.tokens));
  put(5,8,clip(flatText(a.text),65),fg,1);
  if(a.kind==='memory'){
   row(10,'Origin',a.origin||'Workshop sample');row(11,'Saved',(a.actor||'Sample')+' · '+(a.date||'Earlier'));row(12,'Last used',a.last||v.kbLast?.[a.id]||'Not recorded');
   key(19,'E Edit','e');key(29,'Del Forget','Delete',amber);key(42,'S Share…','s',purple)
  }else if(a.kind==='skills'){
   row(10,'Invoke','/skill '+a.id);row(11,'Trust',a.trusted?'Reviewed · No extra permissions':'Review required');row(12,'Lifetime','Current task');
   key(19,'U Use','u');key(27,a.state==='Disabled'?'D Enable':'D Disable','d',amber);key(39,'F Files','f')
  }else{
   row(10,'Order','Personal → project → directory');row(11,'Authority','Cannot expand tool or sandbox permissions');
   key(19,'E Edit','e');if(a.legacy)key(30,'A Adopt','a',purple)
  }
  note(a.reason||'Available when relevant. Advisory only.');key(5,'Enter File','Enter',mint)
 }else{
  const names={audit:'Change log',diff:'Review changes',file:a?.path||'Memory',trust:'Trust this skill?',delete:'Forget this memory?',merged:'Combined instructions',support:'Supporting files'};
  frame(clip(names[page]||label,46),who,sky);
  kbLines(s).slice(p.scroll,p.scroll+8).forEach((l,i)=>put(5,6+i,l,l.startsWith('+')?mint:l.startsWith('−')?red:fg));
  note(page==='delete'?'Removes this entry. Existing transcripts stay intact.':page==='trust'?(v.kbUpdate?'+ Verify CRLF line endings.':'Review the source. No permission changes.'):page==='diff'?'Only the local workshop copy will change.':plan.warnings[0]||'↑ ↓ Scroll',dim);
  if(['diff','trust','delete'].includes(page))key(5,page==='delete'?'Y Forget':page==='trust'?'Y Trust & use':'Y Apply','y',amber)
 }
 if(p.msg)note(p.msg,amber);
 end(16,'Esc Back',dim,'Escape')
}
