const settingHints={
 'context.autocompact':['Compact between steps when needed.','Ask before summarizing older work.','Wait for me to compact or switch.'],
 'appearance.style':['Mountain scene and activity indicators.','A quiet, compact composer.'],
 'composer.enter':['Shift+Enter adds a line.','Ctrl+Enter sends. Ctrl+G steers.']
};
const prefLinks={'context.autocompact':'F6 Usage','context.warning':'F6 Usage','models.model':'F7 Model','models.effort':'F7 Model','models.fallback':'F6 Usage','subagents.concurrency':'F4 Subagents','output.wrap':'F5 Output','permissions.mode':'Ctrl+O','permissions.network':'Ctrl+O','context.attachment_warning':'@ Files','sessions.history':'/recall'};
const scopeName={session:'This session',agent:'This agent in repo',repo:'This repository',user:'My default'};
const settingImpact=(s,id)=>({session:'Only the current conversation',agent:s.identity+' in '+current(s).root,repo:'My agents in '+current(s).root,user:'All my repositories and agents'})[id];
const prefRows=(v,d)=>prefOrder.filter(id=>d.allowed.includes(id)||v.settings[id][d.key]!==undefined);
function matchingPrefs(s){
 const p=s.settings,v=current(s),q=p.query.toLowerCase().trim();
 return prefs.filter(d=>{
  if(p.overrides&&!(d.allowed.some(k=>v.settings[k][d.key]!==undefined)||['project','cli'].includes(prefSource(v,d.key))))return false;
  if(!q)return !d.advanced||p.overrides||p.inspect;
  const hay=[d.key,d.group,d.name,d.tags,d.help].join(' ').toLowerCase();
  return q.split(/\s+/).every(w=>hay.includes(w))
 })
}
function openSettings(s,q='',inspect=false){
 if(['approve','ask'].includes(s.overlay))s.waiting=s.overlay;
 s.overlay='settings';s.mode='chat';s.focus=-1;s.notice='';
 s.settings={page:'list',query:q,pick:0,overrides:false,inspect,info:'',error:''}
}
function chooseSetting(s,d,scope){
 const v=current(s),p=s.settings;
 p.d=d;p.fixed=scope;p.info='';p.error='';
 if(!d.allowed.length||prefLocked(v,d.key)){p.page='source';p.source=0;return}
 if(d.key==='permissions.mode'){openPermissions(s);return}
 const val=scope&&v.settings[scope][d.key]!==undefined?v.settings[scope][d.key]:prefValue(v,d.key);
 p.val=val;p.page='choose';p.number=String(val);p.replace=true;p.index=Math.max(0,d.values.indexOf(val))
}
function scopeSetting(s){
 const p=s.settings,v=current(s),d=p.d;
 p.pos=Math.max(0,d.allowed.indexOf(p.fixed||prefSource(v,d.key)));
 p.page='scope';p.error=''
}
function directSetting(s,text){
 const m=/^([\w.-]+)(?:\s+|=)(.*)$/.exec(text);
 const d=prefByKey.get(m?.[1]||text);
 openSettings(s,d?.key||text.split(' ')[0]);const p=s.settings;
 if(!d){p.error='Unknown key · Try '+nearestPref(text.split(' ')[0]);return}
 chooseSetting(s,d);
 if(d.key==='permissions.mode'){
  const v=fromText(d,m?.[2]||'');if(v)s.permIndex=permissions.indexOf(v);return
 }
 if(p.page!=='choose'||!m)return;
 const value=fromText(d,m[2]);
 if(value===undefined){p.error='Invalid value · Select a supported choice';return}
 p.val=value;p.index=d.values.indexOf(value);p.number=String(value);scopeSetting(s)
}
const configCommands=['check','edit','export','path','reload'];
const configHelp=['Validate without applying.','Open personal TOML preferences.','Save a sanitized TOML file.','Show preference file locations.','Review and load external changes.'];
Object.assign(argumentProviders,{
 settings:{label:'Find settings',verb:'Open',freeText:true,suggest:(s,q)=>[{name:q||'All',value:q,note:'Filter by setting, purpose or category.'}],run:(s,a)=>openSettings(s,a.value)},
 set:{label:'Set preference',verb:'Review',freeText:true,suggest:(s,q)=>[{name:q||'key value',value:q,note:'Example   /set context.autocompact ask'}],run:(s,a)=>directSetting(s,a.value)},
 config:{label:'Configuration',verb:'Open',empty:'Choose check, edit, export, path or reload.',suggest:()=>configCommands.map((name,i)=>({name,note:configHelp[i]})),run:(s,a)=>configCommand(s,a.name)}
});
function configCommand(s,cmd){
 openSettings(s,'',true);
 if(!cmd)return;
 const p=s.settings,io=prefsIO(s);p.page=cmd;p.offset=0;
 if(cmd==='edit'){
  try{
   if(io.edit){io.edit();cmd=p.page='reload'}
   else{
    const text=readSource(s,'user');
    if(text==='!! unreadable configuration')throw Error('Cannot read the personal configuration.');
    if(/(?:credential|password|secret|api[_-]?key|access[_-]?token)\s*=/i.test(text))throw Error('Remove inline credentials in the source before editing.');
    p.original=text;p.doc={};setDraft(p.doc,text||'# Personal zrig preferences\n');return
   }
  }catch(e){p.page='message';p.error=e.message;return}
 }
 if(cmd==='path')p.lines=io.paths;
 if(cmd==='check'||cmd==='reload'){
  p.candidate=prefsCandidate(s);p.lines=[...p.candidate.errors,...p.candidate.warnings];
  const staged={...s,config:{...p.candidate,cli:s.config.cli}},v=current(s),layers=prefLayers(staged,v);
  layers.session=v.settings.session;
  p.changes=prefs.filter(d=>prefValue(v,d.key)!==prefValue({settings:layers},d.key));
  if(cmd==='reload'&&p.candidate.docs.policy.text!==s.config.docs.policy.text)
   p.lines.push('Organization policy · Applies to all open agents');
  if(cmd==='reload')p.lines.push(...p.changes.map(d=>d.name+' · '+prefLabel(prefValue(v,d.key))+' → '+prefLabel(prefValue({settings:layers},d.key))));
  p.review=p.changes.some(d=>d.sensitive)||p.candidate.docs.policy.text!==s.config.docs.policy.text;
  if(!p.lines.length)p.lines=[cmd==='check'?'All available files passed validation.':'No value changes in this session.'];
  prefWatch(s)
 }
}
function applyPrefPolicy(s){
 const active=s.active;
 for(const v of s.list){
  if(!v.settings)continue;
  s.active=v.id;v.settings.policy=prefLayers(s,v).policy;
  setRuntimePrefs(s,v,'permissions.mode');
  if(v.permission===1&&v.job?.state==='running'&&!['plan','tour'].includes(v.job.kind))
   finishWork(s,v,'Policy requires Plan. Execution stopped.',true);
 }
 s.active=active;
 for(const key of ['tools.index','sessions.history'])setRuntimePrefs(s,current(s),key)
}
function reloadPrefs(s){
 const p=s.settings,next=p.candidate;
 if(Object.keys(next.docs).some(k=>next.docs[k].text!==readSource(s,k))){configCommand(s,'reload');s.settings.error='Files changed again · Review the latest values';return}
 if(next.errors.length)return;
 s.config={...next,cli:s.config.cli};s.policyHold=false;rememberPrefs(s);
 const v=current(s);initConversation(s,v,true);
 applyPrefPolicy(s);
 openSettings(s);s.settings.info='✓ Reloaded · Personal settings applied here'
}
function saveSetting(s,scope,val){
 const p=s.settings,v=current(s),d=p.d;
 try{
  const source=commitPref(s,d,scope,val);
  p.info=(val===undefined?'✓ Removed':'✓ Saved')+' · '+(source!==scope&&val!==undefined?prefScopes[source]+' still takes precedence':settingImpact(s,scope));
  if(p.extensions){extResume(s,p.info);return}
  p.page='list';p.preview=null;p.error='';
  p.pick=Math.min(p.pick,Math.max(0,matchingPrefs(s).length-1))
 }catch(e){p.error=e.message}
}
function settingsKey(s,k){
 const p=s.settings,v=current(s),d=p.d,page=p.page,io=prefsIO(s);
 const ch=k.length===1?k.toLowerCase():k;
 if(k==='Escape'){
  p.error='';p.info='';
  if(p.extensions&&['source','list','choose'].includes(page)&&!p.fixed){extResume(s);return}
  if(page==='list'||['message','path','check','reload','edit','export'].includes(page))s.overlay='';
  else if(page==='scope')p.page='choose';
  else if(page==='reset')p.page='source';
  else if(page==='review')p.page=p.before;
  else p.page=p.fixed&&page==='choose'?'source':'list';
  return
 }
 if(/^F(?:[1-9]|10)$/.test(k))return;
 p.error='';p.info='';
 if(k.startsWith('cfgRow:')){
  const i=+k.slice(7);
  if(page==='list')p.pick=i;if(page==='source')p.source=i;if(page==='scope')p.pos=i;
  if(page==='choose'){p.index=i;p.val=d.values[i]}
  k='Enter'
 }
 const nav=(n,i,count=5)=>selectRow(k,n,i,count);
 if(page==='list'){
  const rows=matchingPrefs(s),item=rows[p.pick];
  if(k==='Tab'){p.overrides=!p.overrides;p.pick=0;return}
  if(k==='Enter'&&item){
   if(!p.inspect){chooseSetting(s,item);return}
   k=' '
  }
  if((k===' '||k==='Space')&&item){
   p.page='source';p.d=item;p.source=Math.max(0,prefRows(v,item).indexOf(prefSource(v,item.key)));return
  }
  if(k==='Backspace'||k.length===1||k.startsWith('prefInput:')||k.startsWith('paste:')){
   p.query=(k==='Backspace'?p.query.slice(0,-1):k.startsWith('prefInput:')?k.slice(10):p.query+(k.startsWith('paste:')?k.slice(6):k)).slice(0,60);
   p.pick=0;return
  }
  p.pick=nav(rows.length,p.pick);return
 }
 if(page==='source'){
  const ids=prefRows(v,d);p.source=nav(ids.length,p.source);const id=ids[p.source];
  if(k==='Enter'||k==='Delete'){
   if(!d.allowed.includes(id)||prefLocked(v,d.key)||p.inspect){p.error='Read only · Change preferences in Settings';return}
   if(k==='Delete'){
    if(v.settings[id][d.key]===undefined||d.key==='permissions.mode'){p.error='No removable preference at this level';return}
    p.page='reset';p.scope=id
   }else chooseSetting(s,d,id)
  }
  return
 }
 if(page==='choose'){
  if(prefNumber(d)){
   if(k==='Backspace'){p.number=p.number.slice(0,-1);p.replace=false}
   if(/^\d$/.test(k)||k.startsWith('paste:')||k.startsWith('prefInput:')){
    p.number=(k.startsWith('prefInput:')?k.slice(10):(p.replace?'':p.number)+(k.startsWith('paste:')?k.slice(6):k)).slice(0,12);
    p.replace=false
   }
   p.val=fromText(d,p.number);
   if(p.val===undefined){p.error='Enter an integer from '+d.values.join(' to ');return}
  }else{
   p.index=nav(d.values.length,p.index);p.val=d.values[p.index]
  }
  if(k==='Enter')scopeSetting(s);
  return
 }
 if(page==='scope'||page==='reset'){
  if(page==='scope'){p.pos=nav(d.allowed.length,p.pos);p.scope=d.allowed[p.pos]}
  if(k==='Enter'){
   const value=page==='reset'?undefined:p.val;
   if(d.sensitive){p.before=page;p.proposed=value;p.page='review'}
   else saveSetting(s,p.scope,value)
  }
  return
 }
 if(page==='review'){if(ch==='y')saveSetting(s,p.scope,p.proposed);return}
 if(page==='edit'){
  if(k==='configSave'){
   try{
    const next=readPrefs(p.doc.draft);
    if(next.errors.length)throw Error(next.errors[0]);
    io.write(p.doc.draft,p.original);configCommand(s,'reload')
   }catch(e){p.error=e.message}
  }else if(k==='ArrowUp'||k==='ArrowDown')vertical(p.doc,64,k==='ArrowUp'?-1:1);
  else if(!editText(p.doc,k==='Enter'?'newline':k,true)&&k.length===1)replaceRange(p.doc,p.doc.cursor,p.doc.cursor,k);
  return
 }
 if(page==='export'&&k==='Enter'&&!p.file){
  try{
   const name='zrig-preferences-'+Date.now()+'.toml';
   io.export(name,sanitizePrefs(v));p.file=name
  }catch{p.error='Could not export preferences'}
  return
 }
 if(page==='reload'&&!p.candidate.errors.length&&ch===(p.review?'y':'Enter'))reloadPrefs(s);
 else if(p.lines)p.offset=nav(Math.max(0,p.lines.length-5),p.offset)
}
function drawSettings(s,{frame,line,put,end,band,clip,preview}){
 const v=current(s),p=s.settings,d=p.d,page=p.page,who=s.identity+' · '+v.root;
 const label=(val,def=d)=>prefLabel(val,def);
 const action=(x,t,id,c=sky)=>put(x,16,t,c,1,null,id);
 const back=(t='Esc Back')=>end(16,t,dim,'Escape');
 const note=(text,c=fg)=>{band(14,4,68,navy);put(5,14,clip(text,66),c,1)};
 const range=(n,i,size=5)=>Math.max(0,Math.min(i-2,n-size));
 const choiceRow=(y,i,on)=>line(y,on,'cfgRow:'+i);
 if(page==='list'){
  const rows=matchingPrefs(s),total=rows.length,start=range(total,p.pick),item=rows[p.pick];
  frame(p.inspect?'Configuration':p.overrides?'Settings · Overrides':'Settings',who,sky);
  put(5,6,'',sky,1);put(8,6,p.query.slice(-35)||' Filter by name or purpose',p.query?fg:dim,1);
  put(8+Math.min(35,p.query.length),6,' ',base,0,sky);
  end(6,total>5?(start+1)+'–'+(start+5)+' / '+total:total+(total===1?' match':' matches'));
  put(7,7,'Setting',dim);put(34,7,'Current value',dim);put(55,7,'Source',dim);
  rows.slice(start,start+5).forEach((r,i)=>{
   const y=8+i,on=item===r,src=prefSource(v,r.key);
   choiceRow(y,start+i,on);
   put(7,y,clip(r.name,25),on?sky:fg,on);put(34,y,clip(label(prefValue(v,r.key),r),19),on?mint:fg,on);
   const locked=prefLocked(v,r.key)||!r.allowed.length;
   put(55,y,locked?'▣ '+(r.key==='models.credentials'?'Host':r.key==='permissions.network'?'Project':prefScopes[src]):prefScopes[src],locked?amber:src==='agent'?purple:dim);
   const idx=r.name.toLowerCase().indexOf(p.query.toLowerCase());
   if(p.query&&idx>=0&&idx<24)put(7+idx,y,r.name.slice(idx,Math.min(24,idx+p.query.length)),base,1,mint)
  });
  if(item){
   put(5,13,clip(item.group+'  /  '+item.key+(item.advanced?'  ·  Advanced':''),65),purple);
   if(total===1){
    put(7,10,item.group+(prefLinks[item.key]?'  /  '+prefLinks[item.key]:''),sky,1);
    put(7,11,clip(item.help,63),fg)
   }
   note(p.info||settingHints[item.key]?.[item.values.indexOf(prefValue(v,item.key))]||(total===1?'Use Space to inspect each source.':item.help),p.info?mint:fg)
  }else put(6,10,rows.length?'Choose a setting.':p.overrides?'No matching overrides. Tab shows all settings.':'No matches. Try tokens, history or appearance.',dim);
  put(5,16,'↑ ↓',dim);action(11,p.inspect?'Enter Why':'Enter Edit','Enter',mint);action(24,'Space Why','Space');action(37,p.overrides?'Tab All':'Tab Overrides','Tab',purple);back('Esc Close')
 }else if(page==='choose'){
  frame(d.name,d.group+(prefLinks[d.key]?' · '+prefLinks[d.key]:''),sky);
  put(5,6,clip(d.help,65),fg);const now=prefValue(v,d.key);
  if(prefNumber(d)){
   put(6,8,'Current',dim);put(24,8,label(now),fg);
   put(6,10,'New value',dim);put(24,10,p.number,sky,1,p.replace?cursorBG:night);
   put(24+p.number.length,10,' ',base,0,mint);put(39,10,d.key.includes('attachment')?'tokens':d.key.includes('warning')?'percent':'workers',dim);
   put(6,12,'Range   '+d.values.map(fileNumber).join(' – '),dim)
  }else{
   const start=range(d.values.length,p.index);
   d.values.slice(start,start+5).forEach((val,i)=>{
    const y=8+i,n=start+i;
    choiceRow(y,n,n===p.index);put(7,y,label(val),n===p.index?sky:fg,1);
    if(settingHints[d.key])put(d.key==='composer.enter'?23:21,y,clip(settingHints[d.key][n],d.key==='composer.enter'?36:39),fg);
    if(val===now)end(y,'✓ Current',mint)
   });
   if(d.group==='Appearance')preview(d.key,p.val)
  }
  note('Preview   '+label(now)+'  →  '+label(p.val),sky);
  put(5,16,prefNumber(d)?'Type value':'↑ ↓ Choose',dim);action(19,'Enter Choose scope','Enter',mint);back()
 }else if(page==='scope'){
  frame('Where should this apply?',d.name,purple);
  put(5,7,label(prefValue(v,d.key))+'  →  '+label(p.val),mint,1);
  d.allowed.forEach((id,i)=>{
   const y=i+9;choiceRow(y,i,i===p.pos);put(7,y,scopeName[id],i===p.pos?sky:fg,1);put(29,y,settingImpact(s,id),i===p.pos?fg:dim)
  });
  const id=d.allowed[p.pos],src=prefSource(v,d.key);
  note(prefOrder.indexOf(src)<prefOrder.indexOf(id)?'Still overridden by '+prefScopes[src]+' here.':id==='session'?'Only this session changes.':id==='user'&&d.group==='Appearance'?'This window and future launches.':'Applies here and in new matching sessions.',mint);
  put(5,16,'↑ ↓ Scope',dim);action(20,d.sensitive?'Enter Review':'Enter Save','Enter',mint);back()
 }else if(page==='source'){
  const src=prefSource(v,d.key),ids=prefRows(v,d),start=range(ids.length,p.source,6);
  frame('Why '+label(prefValue(v,d.key))+'?',d.name,purple);
  put(5,6,clip(d.key,63),sky);
  ids.slice(start,start+6).forEach((id,i)=>{
   const y=7+i,val=v.settings[id][d.key];choiceRow(y,start+i,start+i===p.source);
   put(7,y,scopeName[id]||prefScopes[id],id===src?sky:fg,1);put(31,y,val===undefined?'Inherit':label(val),id===src?mint:dim);
   if(id===src)end(y,'✓ In use',mint)
  });
  const id=ids[p.source];
  note(d.key==='permissions.network'?'Project rule · Ctrl+O opens sandbox details.':d.key==='models.credentials'?'Managed by the host. No credential values are displayed.':prefLocked(v,d.key)?(src==='cli'?'Process override · Ends on exit.':'Locked by organization policy.'):settingImpact(s,id)||'Inherited when no higher preference applies.',purple);
  put(5,16,'↑ ↓ Choose',dim);
  if(!p.inspect&&d.allowed.length&&!prefLocked(v,d.key)){action(18,'Enter Edit','Enter',mint);action(31,'Del Reset…','Delete',amber)}
  back()
 }else if(page==='reset'||page==='review'){
  const reset=page==='reset'||p.before==='reset',id=p.scope;
  const trial={settings:{...v.settings,[id]:{...v.settings[id],[d.key]:reset?undefined:p.val}}};
  frame(page==='review'?'Review change':'Remove override?',d.name,amber);
  put(5,7,settingImpact(s,id),fg,1);put(5,9,'Current',dim);put(26,9,label(prefValue(v,d.key)),fg);end(9,prefScopes[prefSource(v,d.key)]);
  put(5,10,reset?'After reset':'After save',dim);put(26,10,label(prefValue(trial,d.key)),mint,1);end(10,prefScopes[prefSource(trial,d.key)]);
  put(5,12,clip(d.help,65),fg);
  note(({models:'Future requests may use another provider or account.',sessions:'Saved data stays on disk. New data follows this setting.',plugins:'Applies to future plugin actions in this scope.',mcp:'Tool access changes on the next call. Writes always ask.',output:'Selected text may be sent to the device clipboard.'})[d.group.toLowerCase()]||'Other open sessions keep their settings.',amber);
  action(5,page==='review'?'Y Confirm':'Enter Remove override',page==='review'?'y':'Enter',amber);back('Esc Cancel')
 }else if(page==='edit'){
  frame('Personal TOML','config.toml',sky);
  const layout=draftLayout(p.doc,64),first=Math.max(0,layout.line-8);
  layout.rows.slice(first,first+9).forEach((r,i)=>{put(5,6+i,r.text,r.text.startsWith('#')?dim:fg);if(first+i===layout.line)put(5+layout.x,6+i,r.text[layout.x]||' ',base,1,mint)});
  action(5,'Ctrl+X Validate & save','configSave',mint);put(31,16,'Enter New line',dim);back('Esc Cancel')
 }else if(page==='export'){
  frame('Export preferences','TOML',sky);
  put(5,8,'Portable defaults only. No credentials, session changes,',fg);
  put(5,9,'sensitive settings, policy, grants or personal paths.',fg);
  note(p.file||'Export the current portable settings as personal defaults.',mint);
  if(!p.file)action(5,'Enter Export','Enter',mint);back()
 }else{
  const issues=p.candidate?.errors.length,items=p.lines||[];
  frame(({path:'Configuration paths',reload:'Review reload',check:'Check configuration'})[page]||'Configuration',issues?'Invalid':page==='path'?'Local files':'TOML',issues?amber:sky);
  items.slice(p.offset,p.offset+6).forEach((t,i)=>put(5,7+i,clip(t,66),issues?amber:fg));
  if(page==='reload'&&!issues){
   note(p.review?'Review privacy, account and policy changes before applying.':'Other open sessions keep their personal preferences.',p.review?amber:dim);
   action(5,p.review?'Y Confirm reload':'Enter Reload',p.review?'y':'Enter',mint)
  }else if(issues)note('Keeping the last valid preferences. Fix the file first.',amber);
  if(items.length>6)put(28,16,'↑ ↓ Scroll',dim);
  back()
 }
 if(p.error)note(p.error,amber)
}
