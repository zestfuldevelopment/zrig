// A second presentation of the same running workshop. All submitted actions
// enter the existing controller. Only unsent text and inspection state are local.
const mob={mode:'auto',page:'',drafts:new WeakMap(),expanded:false,offline:false,filter:'',serial:0};
function mstoreKey(v){return 'zrig-mobile-draft-v1-'+JSON.stringify([s.identity,!!s.first,v.root,v.ref,v.id])}
function msave(v,text){
 mob.drafts.set(v,text);
 try{
  const key=mob.owner===v?mob.storageKey:mstoreKey(v);
  if(prefValue(v,'sessions.drafts')&&text)window.localStorage.setItem(key,text);
  else window.localStorage.removeItem?.(key)
 }catch{mob.message='Draft kept in memory only'}
}
function mread(v){
 if(mob.drafts.has(v))return mob.drafts.get(v);
 try{return prefValue(v,'sessions.drafts')?window.localStorage.getItem(mstoreKey(v))||'':''}catch{return ''}
}
const mh=x=>String(x??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const mb=(action,label,cls='raised')=>'<button type="button" data-m="'+mh(action)+'" class="'+cls+'">'+mh(label)+'</button>';
const mr=(action,name,value='›')=>'<'+(action?'button data-m="'+mh(action)+'"':'div')+' class="entry"><span>'+mh(name)+'</span><span>'+mh(value)+'</span></'+(action?'button':'div')+'>';
const mp=(str,cls='')=>'<p class="'+cls+'">'+mh(str)+'</p>';
function mhtml(id,html){
 const el=$(id);if(el.mlast===html)return;
 const active=el.contains(document.activeElement)?document.activeElement.dataset.m:null;
 el.innerHTML=html;el.mlast=html;
 if(active)Array.from(el.querySelectorAll('[data-m]')).find(n=>n.dataset.m===active)?.focus({preventScroll:true})
}
function mview(mode){
 mob.mode=mode;$('presentation').value=mode;
 const w=window.innerWidth;
 document.body.dataset.view=mode==='auto'?(w<=600?'phone':w<=980?'tablet':'terminal'):mode;
 $('phone').hidden=document.body.dataset.view==='terminal';
 if(draw)refresh()
}
const mfileDrafts=new WeakMap(),mfiles=v=>mfileDrafts.get(v)||[];
function mwithFiles(fn){
 const v=current(s),prior=v.files;
 if(v.mobileStaging)return fn();
 v.mobileStaging=true;v.files=mfiles(v);
 try{return fn()}finally{mfileDrafts.set(v,v.files||[]);v.files=prior;delete v.mobileStaging}
}
function mkeys(...keys){
 for(const k of keys){
  if(s.overlay==='files'||k.startsWith('importFiles:')||k==='attachments'||k==='filesDemo')mwithFiles(()=>clipboard.key(k));
  else clipboard.key(k)
 }
}
function mpage(page=''){mob.page=page;mob.expanded=false;mob.filter='';mob.diff=false;mob.more=false}
function mrequest(){
 const v=current(s),kind=['approve','ask'].includes(s.overlay)?s.overlay:s.waiting;
 if(!['approve','ask'].includes(kind))return '';
 return JSON.stringify([s.identity,s.active,v.turns.length,kind,s.mobileRevision||0,v.permission,cageStatus(v),v.audit?.length,v.receipts?.length])
}
function mcommand(q,execute){
 mpage();mkeys('slashDemo');
 if(inlineMenu(s)){
  mkeys('filter:'+q);
  const a=slashArgs(s),r=a?a.items:commands(s);
  if(execute&&r.length&&(a?r.length===1:slashName(r[0][1])===q))mkeys('Enter')
 }
}
function msend(steer){
 const v=current(s),d=$('mdraft').value;
 if(mob.offline||s.ap||s.overlay||s.gate!=='open'||s.confirm||s.mode!=='chat')return;
 if(d.startsWith('/')){mob.fromDraft=true;mcommand(d.slice(1).trim(),true);if(!inlineMenu(s)){msave(v,'');$('mdraft').value=''}return}
 if(!d.trim()&&!mfiles(v).length)return;
 const keep={};for(const k of ['draft','cursor','folds','undos','redos','topLine','goal'])keep[k]=v[k];
 setDraft(v,d);s.focus=-1;
 try{mwithFiles(()=>mkeys(steer?'steerNow':sendKey(v)));
 if(!v.draft){msave(v,'');$('mdraft').value=''}
 }finally{Object.assign(v,keep);saveDraft(s,v)}
 mob.follow=true
}
function mdecision(kind){
 const ask=kind==='ask';
 let body=mp(current(s).title,'soft')+'<div class="warn">'+mp(ask?'Where should CSV quoting be handled?':'Allow an edit to the CSV writer?','heavy')+
 (ask?mp('Client keeps the service unchanged. Host applies the fix for everyone.'):mp(editPath,'cool')+mp('Quote fields containing commas before writing each row.')+mp('One edit to this file.','hot')+mb('diff',mob.diff?'Hide change':'Inspect change','wide')+
 (mob.diff?'<pre>− writer.write(field)?;\n+ writer.write(&amp;quote_csv(field))?;</pre>':''))+'</div>';
 let actions='';
 if(ask){
  body+=mb('reply:0','Client','wide raised')+mb('reply:1','Host','wide raised')+'<textarea maxlength="60" id="mreply" placeholder="Other answer" aria-label="Custom answer"></textarea>';
  actions=mb('reply:2','Submit answer','wide solid')
 }else if(mob.more){
  body+=mp('Allow edits to this file for the rest of this session? The grant expires on exit.','hot');
  actions=mb('reply:2','Confirm session access','wide raised')+mb('more','Cancel','wide')
 }else{
  body+=mp('The agent is waiting. Closing leaves this request open.','soft');
  actions=mb('reply:0','Allow once','wide raised')+'<div class="row">'+mb('reply:1','Deny','grow raised bad')+mb('more','More options','grow raised')+'</div>'
 }
 return [ask?'Question':'Approval request',body,actions]
}
function msharedPanel(){
 const o=s.overlay,v=current(s),ex=o==='execution'||exRelated(s),pf=o==='proof';
 if(s.ap)return ['Appearance',mp(s.ap.item.help,'soft')+apOptions.map((a,i)=>mr('key:apRow:'+i,(a===s.ap.item?'› ':'')+a.name,apGet(s,a.id)??'Keep')).join(''),mb('key:ArrowLeft','‹','raised')+mb('key:ArrowRight','›','raised')+mb('key:Enter','Save selection','solid')];
 if(o==='setup'){
  const t=obView(s);return [t.title,mp(t.sub,'cool')+t.body.map(x=>mp(x)).join('')+t.rows.map(([n,b],i)=>mr('ob:'+i,n,b)).join('')+mp(s.ob.msg||t.note,'hot')+mp(t.foot,'soft'),mb('key:Enter','Enter')+mb('key:y','Y')+mb('key:Tab','Tab')+mb('key: ','Space')]
 }
 if(ex||pf){
  const p=pf?s.pf:s.control,tabs=pf?pfTabs:exTabs,rows=pf?pfRows(s):exRows(s),prefix=pf?'pf':'ex';
  let body=exRelated(s)?'':'<div class="row">'+tabs.map((t,i)=>mb('key:'+prefix+'Tab:'+i,t,p.tab===i?'solid':'chip')).join('')+'</div>';
  const r=pf?p.r:v.ex?.record;
  if(r)body+=mp(r.objective,'soft')+mp(r.outcome+' · '+pfMoney(r.cents)+' est.',r.check==='Failed'?'bad':'good');
  if(p.page)body+=mp(p.page,'heavy');
  body+=mp(p.msg,'hot')+rows.map((row,i)=>mr(row.next?'key:'+prefix+'Row:'+i:'',row.name??row.label,row.value+(row.next?' ›':''))).join('');
  let actions=pf?mb('key:t','Tasks')+mb('key:e',p.page==='Preview'?'Export':'Export options'):mb('key:t','Activity')+mb('key:p',v.ex?.phase==='Paused'?'Resume':'Pause')+mb('key:x','Stop…','raised bad');
  if(exRelated(s))actions=mb('key:F10','Execution');
  else if(ex&&v.ex?.sim)actions+=mb('key: ','Step')+mb('key:a',v.ex.auto?'Manual':'Auto');
  return [pf?'Evidence':exRelated(s)?exLinks[o].slice(4):'Execution',body,actions]
 }
 if(o==='more'){
  const a=slashArgs(s),rows=a?a.items:commands(s);
  return [a?a.label:'Commands',(rows.length?rows.map((r,i)=>mr(r.disabled?'':'cmd:'+i,a?r.name:'/'+slashName(r[1]),a?r.note:r[0])).join(''):mp('No matches. Try another name.')),mb('key:ArrowRight','Complete')+mb('key:Enter','Choose'),s.term]
 }
 if(o==='files'&&s.picker.mode==='list'){
  const rows=fileMatches(s);
  return ['Project files',mp(s.fileNote||'Reference a file or attach a snapshot.','soft')+rows.map((r,i)=>'<div class="entry"><span>'+mh(r.path)+'</span><span>'+mb('ref:'+i,'@','cool')+mb('snap:'+i,'Attach','chip')+'</span></div>').join(''),mb('back','Done','wide solid'),s.fileTerm]
 }
 if(o==='output'&&!exRelated(s)){
  return ['Output',commandRows(s).map((r,i)=>'<details '+(i===s.agent?'open':'')+'><summary>'+mh(r.cmd+' · '+r.state)+'</summary><pre>'+mh(r.lines.join('\n'))+'</pre></details>').join('')||mp('No recorded output yet.')]
 }
 // Less frequently used panels retain their generated actions and hotkeys.
 let body='',used=new Set();
 for(const row of grid){
  if(['skyline','asciiSky'].includes(row[2][4]))continue;
  const t=row.map(c=>c[0]).join('').replace(/[╭╮╰╯│─]/g,'').trim().replace(/ +/g,' ');
  if(!t||t.startsWith('F1 '))continue;
  const keys=[...new Set(row.map(c=>c[4]).filter(k=>k&&!used.has(k)&&!k.startsWith('caret:')&&!/^F\d+$/.test(k)))];
  if(!keys.length)body+=mp(t);
  else for(const k of keys){
   used.add(k);const label=row.filter(c=>c[4]===k).map(c=>c[0]).join('').trim();
   body+=mr('key:'+k,keys.length===1?t:label||k)
  }
 }
 return [o||s.mode,body+'<input id="mkeys" aria-label="Panel input" placeholder="Type a shortcut or text">',['ArrowUp','ArrowDown','ArrowLeft','ArrowRight','Tab',' ','Backspace','Enter'].map((k,i)=>mb('key:'+k,['↑','↓','←','→','Tab','Space','⌫','Enter'][i])).join('')]
}
function mcontent(v,st,cost,record){
 const x=v.ex,p=mob.page,hero=!s.min&&s.scene==='horizon'&&!st.linear&&!st.mono&&st.glyphs!=='ASCII'?'<img class="hero" alt="" src="'+artwork.src+'">':'';
 if(p==='lab')return ['Workshop',mp('Presentation','soft')+['auto','terminal','phone','tablet','both'].map((k,i)=>mr('mode:'+k,['Auto','Terminal','Phone','Tablet','Side by side'][i],mob.mode===k?'Selected':'›')).join('')+mr('disconnect','Disconnect phone')+mr('haptics','Haptics',mob.haptics?'On':'Off')+mr('notif','Simulate notification')+mr('appearance','Appearance')+mp('Simulate an event','soft')+'<select id="msim" aria-label="Simulation">'+$('simulate').innerHTML+'</select>'+mr('demo:restart','Reset workshop')+mr('demo:firstRun','First run')];
 if(p==='notification'){
  const label=mrequest()?'Decision required':x?.request?'Intervention needed':cagePaused(v)?'Sandbox unavailable':'No alerts';
  const target=mrequest()?'review':x?.request?'intervention':cagePaused(v)?'key:permission':'';
  return ['Notification preview',mp('zrig · now','soft')+mp(label,'heavy')+mp(target?'Unlock to review.':'Healthy activity remains silent.','soft'),target?mb(target,'Open request','wide solid'):'']
 }
 if(s.ap)return msharedPanel();
 if(s.gate==='exit')return ['Session ended',mb('demo:restart','Restart workshop','wide raised')];
 if(s.gate!=='open')return ['Repository trust',hero+mp('Do you trust this repository?','heavy')+mp(v.root+' · main','hot')+mp('This sample checkout contains AGENTS.md and .zrig/config.toml. zrig can load project settings, read files, edit and run commands within zcage limits.')+mp('Provider and plugin approvals stay separate.','soft')+mb('key:t','Trust for this session','wide raised')+mb('key:trustNow','Trust this repository','wide raised')+mb('key:r','Restricted · chat only','wide cool')+mb('key:n','Exit','wide bad'),mb('appearance','Appearance','cool')+mb('lab','Workshop','soft')];
 if(p==='review')return mdecision(mob.kind);
 if(p==='resolved')return ['Request changed',mp(mob.reason,'hot')+mp('No action was submitted from this screen.'),mb('back','Return to conversation','wide solid')];
 if(p==='queue')return ['Queued instructions',v.queue.map((q,i)=>mp(q)+'<div class="row">'+(i?mb('up:'+i,'↑ Move up'):'')+mb('edit:'+i,'Edit')+mb('remove:'+i,'Remove','bad')+'</div>').join('')||mp('Queue empty'),v.held?mb('key:runHeld','Run held queue','wide solid'):''];
 if(p==='attach')return ['Attachments',mr('key:filesDemo','@ Project files')+mr('upload','Files or photos')+mr('camera','Camera')+(mfiles(v)).map((f,i)=>mr('removeFile:'+i,f.label+' · '+fileCost(f.tokens)+' tokens','Remove')).join('')+mp('Workshop snapshots stay in this browser.','soft')];
 if(p==='menu'||p==='info'){
  const cap=x?.cap??exPref(v,'cents'),spent=record?.cents,res=x?.reserve||0;
  return ['Session',mp(v.title,'heavy')+mp(v.root+' · '+v.ref+' · '+s.identity,'soft')+mr('key:F10','Execution',x?.phase||v.status)+mr('key:F9','Evidence',record?.check||'Inspect')+mr('key:permission','Sandbox',cageLevels[cageStatus(v)])+mr('key:F6','Usage',cost)+
  (cap?mr('budget','Task ceiling',pfMoney(cap))+(spent!=null?mr('','Available',pfMoney(Math.max(0,cap-spent-res)))+mr('','Reserved',pfMoney(res)):''):'')+
  mr('key:F7','Model',options[choice(s)].name)+mr('key:F4','Subagents')+mr('key:F5','Output')+mr('commands','All commands')+mr('appearance','Appearance')+mr('lab','Workshop')+mr('stop','Stop execution…')]
 }
 if(s.overlay||s.mode!=='chat'||s.confirm)return msharedPanel();
 if(!s.provider&&s.focus>=0)return ['Choose a provider',mp('Sample accounts only. Do not enter real credentials.','soft')+obChoices(s).map((id,i)=>mr('key:provider:'+i,obProviders[id],s.detected&&id===0?'Detected':'Connect')).join(''),mb('appearance','Appearance','cool')+mb('lab','Workshop','soft')];
 return null
}
function mobileRender(){
 if(!$('phone')?.addEventListener||$('phone').hidden||!grid)return;
 const v=current(s),st=apStyle(s),x=v.ex,record=x?.record||v.proofs?.[v.cx?.id],cost=record?.cents!=null?pfMoney(record.cents)+' est.':'$'+v.cost+' est.';
 if(mob.offline)return;
 if(mob.owner!==v){
  if(mob.page==='review'){mpage('resolved');mob.reason='The active session changed.'}else mpage();
  mob.owner=v;mob.storageKey=mstoreKey(v);mob.follow=true;$('mdraft').value=mread(v)
 }
 const request=mrequest(),kind=['approve','ask'].includes(s.overlay)?s.overlay:s.waiting;
 if(mob.page==='review'&&request!==mob.token){mpage('resolved');mob.reason=v.receipts?.at(-1)?.text||'Request withdrawn or replaced.'}
 if(request&&mob.seen!==request){
  mob.seen=request;mob.alert=true;
  if(mob.haptics&&st.animate)window.navigator?.vibrate?.(25)
 }
 if(!request){mob.alert=false;mob.closed=''}
 if(mob.page==='review'&&mob.token&&s.policyHold){mob.reason='Policy changed. Check restrictions first.';mpage('resolved')}
 if(!mob.page&&['ask','approve'].includes(s.overlay)&&document.body.dataset.view!=='both'&&mob.closed!==request)mreview();
 const state=rigStatus(record,v,s),running=state.execution==='Running',status=request?'Needs you':state.execution==='Finished'?state.outcome:state.execution==='Running'?state.activity:state.execution;
 $('mtitle').textContent=home(s)?s.identity:v.title;
 mhtml('mstatus',mb('key:F10',status,request||x?.request?'hot':'good')+mb('budget',cost,'soft')+mb('key:permission',cageStatus(v)?cageLevels[cageStatus(v)]:'zcage','soft')+mb('key:F9','Evidence ›','cool'));
 const feed=$('mfeed'),follow=mob.follow||feed.scrollHeight-feed.clientHeight-feed.scrollTop<48;
 let body='';
 if(!v.turns.length){
  if(!s.min&&s.scene==='horizon'&&!st.mono&&!st.linear&&st.glyphs!=='ASCII')body+='<canvas class="hero" id="mhero" width="1728" height="288" aria-hidden="true"></canvas>';
  body+=mp(v.root+' · '+v.ref,'soft')+mp('What should we work on?','heavy')+mp('Use @ for project files or / for commands.','soft');
  if(s.list.some(t=>t.turns.length))body+=mr('demo:continueDemo','Continue last conversation')+mr('key:F2','Recent sessions');
  else body+=mb('example','Fix CSV quoting and keep JSON stable.','block raised')
 }
 if(v.turns.length)body+=mp(s.identity+' · '+v.ref,'soft');
 v.turns.forEach(([q,a],i)=>{
  const j=v.runs?.[i+1];
  body+='<div class="prompt">'+mh(q)+'</div><strong class="good">✻ zrig</strong>'+mp(a);
  if(j?.steers?.length)body+=j.steers.map(n=>mp('Steered · '+n,'cool')).join('');
  body+=(v.receipts||[]).filter(t=>t.turn===i+1).map(t=>mp(t.text,'good')).join('')
 });
 if(v.turns.length){
  const events=record?.events?.slice(-3);
  if(events?.length)body+='<div class="event">'+events.map(e=>'<div class="'+(/Failed|Denied/.test(e.result)?'hot':'soft')+'">'+mh(e.name)+' · '+mh(e.result)+'</div>').join('')+'</div>';
  if(x?.checks?.length)body+=x.checks.map(([k,n])=>mr('key:F9',k,n)).join('');
  if(running||x?.phase==='Paused')body+='<div class="row"><span class="dot '+(st.animate&&!s.min&&!request?'pulse':'')+'"></span><span class="grow good">'+mh(status)+'</span>'+mb('key:F5','Output','cool')+(x?.record?mb('pause',x.phase==='Paused'?'Resume':'Pause','chip'):'')+'</div>';
  else body+=mr('key:F9','Evidence',record?.outcome||'Inspect');
  if(record?.seconds!=null)body+=mp(exTime(record.seconds)+' · '+(record.check||'Unverified')+' · '+cost,'soft');
  if(v.job?.roles?.length&&workers(s).length)body+=mr('key:F4','Delegated work',workers(s).length+' agents ›');
 }
 mhtml('mfeed',body);
 mhero();
 if(follow)feed.scrollTop=feed.scrollHeight;mob.follow=false;
 mhtml('mattention',request?mb('review',(kind==='ask'?'Question':'Approval required')+'   ·   Review ›','wide hot raised'):x?.request?mb('intervention',x.request+' ›','wide hot raised'):cagePaused(v)?mb('key:permission','Sandbox needs attention ›','wide hot raised'):'');
 mhtml('mqueue',(v.queue.length?mb('queue',v.queue.length+' queued · '+v.queue[0].slice(0,28),'block cool'):'')+(mfiles(v).length?mb('attach',mfiles(v).length+' attached · '+fileCost(attachmentTokens(mfiles(v)))+' tokens','block soft'):''));
 $('mnotice').textContent=mob.message||s.notice||'';
 $('msteer').hidden=!running||!!v.cxPending||!!request;
 $('msend').textContent=running?'Queue':'Send';
 const spec=mcontent(v,st,cost,record),sheet=$('msheet');
 for(const id of ['mhead','mfeed','mbottom'])$(id).inert=!!spec;
 sheet.hidden=!spec;
 if(!spec){
  if(mob.panelId&&$('msheet').contains(document.activeElement))$('mfeed').focus({preventScroll:true});
  mob.panelId='';return
 }
 const [title,content,actions='',filter]=spec;
 const id=[title,mob.page,s.overlay,s.pf?.page,s.control?.page,s.picker?.mode].join('|');
 const fresh=mob.panelId!==id;mob.panelId=id;
 sheet.classList.toggle('short',!mob.expanded&&['menu','info','queue','attach','lab'].includes(mob.page));
 $('mexpand').hidden=!['menu','info','queue','attach','lab'].includes(mob.page);
 $('mheading').textContent=title;
 $('mfilter').hidden=filter===undefined;
 if(filter!==undefined){
  if($('mfilter').value!==filter)$('mfilter').value=filter;
  $('mfilter').placeholder=s.overlay==='files'?'Path or #symbol':'Command or arguments'
 }
 mhtml('mpanel',content);mhtml('mactions',actions);
 if(fresh){
  $('mpanel').scrollTop=0;
  if($('phone').contains(document.activeElement)){
   if(filter!==undefined)$('mfilter').focus({preventScroll:true});
   else $('mtop').querySelector('button').focus({preventScroll:true})
  }
 }
}
function mhero(){
 const el=$('mhero');if(el&&!mob.offline&&artwork?.naturalWidth&&view.width)el.getContext('2d').drawImage(view,48,0,1728,288,0,0,1728,288)
}
function mreview(){
 mob.kind=['approve','ask'].includes(s.overlay)?s.overlay:s.waiting;
 mob.token=mrequest();mob.alert=false;mpage('review')
}
function mrespond(i){
 if(mob.page!=='review'||!mob.token||mob.token!==mrequest()||mob.owner!==current(s)||s.policyHold||s.ap||mob.offline)return;
 const answer=$('mreply')?.value.trim();
 if(i===2&&mob.kind==='ask'&&!answer)return;
 if(s.overlay&&s.overlay!==mob.kind){mob.reason='Close the active terminal panel and review again.';mpage('resolved');return}
 if(!s.overlay)mkeys('Tab');
 if(s.overlay!==mob.kind||mrequest()!==mob.token)return;
 if(mob.kind==='approve'&&i===2&&!s.details)mkeys('details');
 mkeys('answer:'+i);
 if(i===2&&mob.kind==='ask')mkeys('reply:'+answer);
 s.approvalVia='phone';try{mkeys('Enter')}finally{delete s.approvalVia}
 if(!mrequest()){mpage();mob.follow=true}
 else{mob.reason='The request could not be applied. Review the current policy.';mpage('resolved')}
}
function moffline(){
 mob.offline=true;mob.when=new Date().toLocaleTimeString();mob.frozen=mrequest();
 $('msheet').hidden=true;for(const id of ['mhead','mfeed','mbottom'])$(id).inert=false;
 mhtml('mstatus',mb('connect','Offline · Reconnect','hot raised'));
 mhtml('mattention','');mhtml('mqueue','');
 $('mnotice').textContent='Last update '+mob.when+' · Draft only';
 for(const b of $('phone').querySelectorAll('button'))b.disabled=b.dataset.m!=='connect'
}
function monline(){
 mob.offline=false;
 for(const b of $('phone').querySelectorAll('button'))b.disabled=false;
 mpage();mob.message='Reconnected · Draft held';
 if(mob.frozen&&mob.frozen!==mrequest()){mpage('resolved');mob.reason=current(s)===mob.owner?current(s).receipts?.at(-1)?.text||'Request expired or changed.':'Session changed.'}
}
function mhandle(action){
 const [op,val]=action.split(':'),i=Number(val),v=current(s);
 if(mob.offline&&op!=='connect')return;
 mob.message='';
 if(op==='disconnect')return moffline();
 if(op==='haptics')mob.haptics=!mob.haptics;
 else if(op==='notif'){mpage('notification')}
 else if(op==='connect')monline();
 else if(op==='mode'){mpage();mview(val);return}
 else if(op==='back'){
  if(mob.page){
   if(mob.page==='review'){mob.closed=mob.token;if(s.overlay===mob.kind)mkeys('Escape')}
   mpage()
  }else if(s.ap||s.overlay||s.mode!=='chat'||s.confirm)mkeys('Escape');
  else if(s.gate!=='open'||!s.provider)mpage('lab')
 }else if(op==='expand')mob.expanded=!mob.expanded;
 else if(op==='example'){$('mdraft').value='Fix CSV quoting and keep JSON stable.';msave(v,$('mdraft').value);$('mdraft').focus()}
 else if(op==='review'&&mrequest())mreview();
 else if(op==='diff')mob.diff=!mob.diff;
 else if(op==='more')mob.more=!mob.more;
 else if(op==='reply')mrespond(i);
 else if(op==='key'||op==='demo'){
  mpage();const k=action.slice(op.length+1);
  if(op==='demo')act(k);else mkeys(k)
 }else if(op==='appearance'){mpage();mkeys('appearanceDemo')}
 else if(op==='ob'){mkeys('ob:'+i,'Enter')}
 else if(op==='commands'){mob.fromDraft=false;mcommand('',false)}
 else if(op==='cmd'){
  const a=slashArgs(s),r=a?a.items:commands(s);
  if(!r[i])return;
  if(!a&&argumentProviders[r[i][1]]){if(!s.slash)mkeys('slashDemo');mkeys('filter:'+slashName(r[i][1])+' ')}
  else mkeys('option:'+i);
  if(!inlineMenu(s)&&mob.fromDraft){msave(v,'');$('mdraft').value='';mob.fromDraft=false}
 }else if(op==='ref'||op==='snap'){
  const f=fileMatches(s)[i];if(!f?.value)return;
  if(op==='snap')mkeys('selectFile:'+i,'Tab');
  else{
   const el=$('mdraft'),label=f.value.label;
   el.value=el.value.replace(/@[^\s]*$/,'')+'@'+(/\s/.test(label)?JSON.stringify(label):label)+' ';
   msave(v,el.value);mkeys('Escape')
  }
 }else if(op==='upload'||op==='camera'){$(op==='upload'?'mupload':'mcamera').click();return}
 else if(op==='removeFile'){mkeys('attachments','removeAt:'+i);if(s.overlay==='files')mkeys('Escape')}
 else if(op==='send'||op==='steer'){msend(op==='steer');if(!$('mdraft').value)$('mdraft').style.height='auto'}
 else if(op==='budget'||op==='pause'||op==='stop'||op==='intervention'){
  mpage();if(s.overlay!=='execution')mkeys('F10');
  if(s.overlay==='execution')mkeys(({budget:'b',pause:'p',stop:'x',intervention:'i'})[op]);
  if(op==='pause'&&s.overlay==='execution')mkeys('Escape')
 }else if(['edit','remove','up'].includes(op)&&v.queue[i]!=null){
  if(op==='edit'){
   const q=window.prompt('Edit queued instruction',v.queue[i]);if(q?.trim())v.queue[i]=q
  }else for(const list of [v.queue,v.queueFiles]){
   if(!list)continue;
   if(op==='remove')list.splice(i,1);else if(i>0)[list[i-1],list[i]]=[list[i],list[i-1]]
  }
  if(!v.queue.length)mpage()
 }else mpage(op);
 refresh()
}
if($('phone')?.addEventListener){
 const root=$('phone'),draft=$('mdraft');
 const fit=()=>{root.style.setProperty?.('--visible',Math.floor(window.visualViewport?.height||window.innerHeight||850)+'px')};
 fit();window.visualViewport?.addEventListener('resize',fit);
 root.hidden=false;
 $('presentation').onchange=e=>mview(e.target.value);
 window.addEventListener('resize',()=>mview(mob.mode));
 root.addEventListener('click',e=>{
  const b=e.target.closest('button[data-m]');if(!b||b.disabled||!root.contains(b))return;
  mhandle(b.dataset.m)
 });
 root.addEventListener('change',async e=>{
  if(e.target.id==='msim'&&e.target.value)mhandle('demo:'+e.target.value);
  if(['mupload','mcamera'].includes(e.target.id)){
   const files=Array.from(e.target.files);e.target.value='';mpage();await receiveFiles(files,true);refresh()
  }
 });
 root.addEventListener('paste',e=>{
  if(e.clipboardData?.files.length&&!mob.offline){e.preventDefault();receiveFiles(Array.from(e.clipboardData.files),true)}
 });
 draft.oninput=()=>{
  msave(mob.owner,draft.value);draft.style.height='auto';draft.style.height=draft.scrollHeight+'px';
  if(mob.offline)return;
  if(draft.value==='/'){mob.fromDraft=true;mcommand('',false);refresh();$('mfilter').focus()}
  else if(/(^|\s)@$/.test(draft.value)){mhandle('key:filesDemo');$('mfilter').focus()}
 };
 $('mfilter').oninput=e=>{if(!mob.offline){mkeys((s.overlay==='files'?'fileInput:':'filter:')+e.target.value);refresh()}};
 root.addEventListener('input',e=>{if(e.target.id==='mkeys'&&e.target.value){const q=e.target.value;e.target.value='';mkeys(...q);refresh()}});
 root.addEventListener('keydown',e=>{
  if(e.isComposing||mob.offline)return;
  if(e.ctrlKey&&e.key.toLowerCase()==='g'&&e.target===draft){e.preventDefault();mhandle('steer');return}
  if(e.ctrlKey&&e.key.toLowerCase()==='k'){e.preventDefault();mob.prefix=true;return}
  if(mob.prefix){mob.prefix=false;e.preventDefault();if(/[0-9]/.test(e.key))mhandle('key:F'+(+e.key||10));else if(e.key.toLowerCase()==='q')mhandle('appearance');return}
  if(e.key==='Escape'&&!$('msheet').hidden){e.preventDefault();mhandle('back');return}
  if(e.target===$('mfilter')&&['ArrowUp','ArrowDown'].includes(e.key)){e.preventDefault();mhandle('key:'+e.key);return}
  if(e.target===$('mfilter')&&e.key==='Enter'){e.preventDefault();mhandle(s.overlay==='files'?'ref:'+s.fileIndex:'cmd:'+s.more);return}
  if(/^F(?:[1-9]|10)$/.test(e.key)){e.preventDefault();mhandle('key:'+e.key);return}
  if(e.target===draft&&e.key==='Enter'&&!e.shiftKey&&(e.ctrlKey||!window.matchMedia?.('(pointer: coarse)')?.matches)){e.preventDefault();if(!e.repeat)mhandle(e.ctrlKey?'steer':'send')}
 });
 mview(location.hash==='#phone'?'phone':location.hash==='#both'?'both':'auto')
}
