// Personal presentation. Kept outside the transcript and model inputs.
const apCommands={appearance:'Appearance',accessibility:'Accessibility',theme:'Theme',contrast:'Contrast',motion:'Motion',glyphs:'Glyphs',linear:'Linear view',repeat:'Speak last update',status:'Status summary'};
const apOptions=[
 ['theme','Theme','Auto Light Dark','Auto follows the host. Light uses the Mist palette.'],
 ['contrast','Contrast','Standard High','High adds a reverse selection and stronger boundaries.'],
 ['motion','Motion','Auto Full Reduced Off','Auto follows reduced motion. Reduced and Off hold the scene.'],
 ['glyphs','Glyphs','Auto Enhanced Unicode ASCII','Unicode replaces private icons. ASCII uses simple markers.'],
 ['color','Color','Auto Truecolor 256 16 Mono Plain','Mono keeps emphasis. Plain removes terminal styling.'],
 ['background','Background','Opaque Terminal Auto','Terminal uses the host background for the main surface.'],
 ['linear','Linear view','Off On','Read updates as lines of text without artwork.'],
 ['updates','Updates','Changes Complete','Complete limits automatic announcements to outcomes.'],
 ['alerts','Attention bell','Off On','Ring once when an action is needed in the terminal.'],
 ['notices','Notices','Timed Persistent','Persistent keeps the last notice available until dismissed.'],
 ['weight','Bold text','On Off','Switch off bold if the host remaps it to bright colors.'],
 ...[['period','.'],['comma',',']].map(([id,key])=>[id,'Ctrl+K '+key,'Off Appearance F1 F2 F3 F4 F5 F6 F7 F8 F9 F10','Personal shortcut. The numbered keys always stay available.']),
 ['reset','Reset appearance','Keep Reset','Reset personal display settings only.']
].map(([id,name,opts,help])=>({id,key:'appearance.'+id,name,values:opts.split(' '),help}));
function apRegister(){
 for(const o of apOptions){
  if(!['glyphs','reset'].includes(o.id))pref('Appearance',o.key,o.name,o.values,o.values[0],o.help,'accessibility display','u');
  if(Object.hasOwn(apCommands,o.id))argumentProviders[o.id]={label:o.name,verb:'Apply',suggest:()=>o.values.map(name=>({name,value:name,note:o.help})),run:(s,item)=>apSet(s,o,item.value)}
 }
}
function apGet(s,id){
 if(s.ap?.item.id===id)return s.ap.value;
 return prefValue(current(s),'appearance.'+id)
}
function apOpen(s,id){
 if(id==='repeat'||id==='status'){
  const t=rigStatus(current(s).ex?.record,current(s),s);s.notice=(id==='repeat'&&s.apLast||[t.execution,t.outcome,t.verification,t.attention==='None'?'':t.attention].filter(Boolean).join(' · ')).slice(0,54);s.apRepeat=(s.apRepeat||0)+1;return
 }
 const item=apOptions.find(o=>o.id===id)||apOptions[id==='accessibility'?1:0];
 s.ap={item,value:prefValue(current(s),item.key)??'Keep'}
}
function apSet(s,item,value){
 if(item.id==='reset'){
  if(value==='Reset'){
   const io=prefsIO(s),raw=s.config.docs.user.text;
   let text=raw;
   try{
    for(const d of prefs)if(d.key.startsWith('appearance.')&&!prefLocked(current(s),d.key))text=patchPref(text,s,current(s),d,'user',undefined);
    const doc=readPrefs(text);if(doc.errors.length)throw Error(doc.errors[0]);
    io.write(text,raw);s.config.docs.user=doc;rememberPrefs(s);
    for(const v of s.list)if(v.settings)for(const key in v.settings.user)if(key.startsWith('appearance.')&&!prefLocked(v,key))delete v.settings.user[key];
    setRuntimePrefs(s,current(s),null);s.notice='Appearance reset'
   }catch(e){s.notice=e.message.slice(0,44)}
  }
 }else if(quickPref(s,item.key,value,'user'))s.notice=item.name+' · '+value;
 s.ap=null
}
function apKey(s,k){
 if(k==='appearanceDemo'||(s.prefix||s.apPrefix)&&/^[qQ]$/.test(k)){
  s.prefix=s.apPrefix=false;apOpen(s,'theme');return true
 }
 if(s.apPrefix){s.apPrefix=false;if(k==='Escape')return true}
 if(!s.ap){
  if(k==='prefix'&&(s.gate!=='open'||s.overlay==='setup'||s.restricted)){s.apPrefix=true;return true}
  if(k==='Escape'&&s.notice&&!s.overlay&&!s.confirm&&apGet(s,'notices')==='Persistent'){s.notice='';return true}
  return false
 }
 const a=s.ap,i=apOptions.indexOf(a.item),vs=a.item.values,n=apOptions.length;
 if(k==='Escape')s.ap=null;
 else if(k==='Enter')apSet(s,a.item,a.value);
 else if(['ArrowLeft','ArrowRight',' ','Tab'].includes(k)&&!prefLocked(current(s),a.item.key))a.value=vs[(vs.indexOf(a.value)+(k==='ArrowLeft'?-1:1)+vs.length)%vs.length];
 else if(/^apRow:/.test(k)||['ArrowUp','ArrowDown','Home','End','PageUp','PageDown'].includes(k)){
  const j=k.startsWith('apRow:')?+k.slice(6):k==='Home'?0:k==='End'?n-1:k==='PageUp'?Math.max(0,i-6):k==='PageDown'?Math.min(n-1,i+6):(i+n+(k==='ArrowUp'?-1:1))%n;
  if(j===i&&k.startsWith('apRow:'))return apKey(s,'ArrowRight');
  apOpen(s,apOptions[j].id)
 }
 return true
}
const apNight=palette.slice();
function apStyle(s){
 const theme=apGet(s,'theme'),light=theme==='Light'||theme==='Auto'&&!!s.store?.light;
 const high=apGet(s,'contrast')==='High',color=apGet(s,'color'),mode=color==='Auto'?s.store?.colors||'Truecolor':color;
 const motion=apGet(s,'motion'),glyphs=apGet(s,'glyphs'),linear=apGet(s,'linear')==='On';
 const animate=!s.apSmall&&s.motion!==false&&!linear&&(motion==='Full'||motion==='Auto'&&!s.store?.reduce);
 return {light,high,mode,linear,animate,glyphs,bg:apGet(s,'background'),bold:apGet(s,'weight')!=='Off',mono:['Mono','Plain'].includes(mode)}
}
const apRgb=h=>[1,3,5].map(i=>parseInt(h.slice(i,i+2),16));
function apLum(hex){
 const a=apRgb(hex).map(c=>c<=10?c/3294.6:((c/255+.055)/1.055)**2.4);
 return .2126*a[0]+.7152*a[1]+.0722*a[2]
}
function apRatio(a,b){const x=apLum(a)+.05,y=apLum(b)+.05;return Math.max(x/y,y/x)}
const apMaps=new Map();
function apPalette({light,high,mono}){
 const id=[light,high,mono].join();
 if(apMaps.has(id))return apMaps.get(id);
 const colors=apNight.slice(),fill=(at,str)=>colors.splice(at,str.split(' ').length,...str.split(' ').map(x=>'#'+x));
 if(light){
  fill(0,high?'ffffff 000000 252525 004c33 003268 632600 4a1f72 870020 333333 f0f0f0 e6f2ff e6f4ee ffeecf f3edf9':'f6f7fa 192236 48556b 00654f 00548f 874200 633ba5 b0233d 8291a8 e5ebf4 e1efff def3e8 ffe9ca f0e9fc');
  fill(39,high?'ffffff c5defa 303030':'ffffff d8e9fc 526078');
  for(const [k,j] of [[16,6],[17,6],[18,6],[23,5],[24,5],[25,7],[35,3],[36,4],[37,6],[38,6]])colors[k]=colors[j]
 }else if(high)fill(0,'000000 ffffff d8e1f2 78ffcd 8ceaff ffda8c dbbeff ffa6ac a4b2cc 101524 071c29 091e1c 270f17 181326');
 if(mono)for(let i=0;i<colors.length;i++)colors[i]=([0,9,10,11,12,13,39,40].includes(i)===light)?'#ffffff':'#000000';
 const pairs=new Map();
 function pair(c,h){
  const k=c*100+h;if(pairs.has(k))return pairs.get(k);
  const ratio=high?7:4.5;
  let bg=colors[h],ink=colors[c];
  const target=apLum(bg)>.179?'#000000':'#ffffff';
  if(apRatio(target,bg)<ratio)bg=target==='#ffffff'?'#000000':'#ffffff';
  if(apRatio(ink,bg)<ratio){
   const rgb=apRgb(ink),to=apRgb(target);
   for(let i=1;i<=20;i++){
    ink='#'+rgb.map((x,j)=>Math.round(x+(to[j]-x)*i/20).toString(16).padStart(2,'0')).join('');
    if(apRatio(ink,bg)>=ratio)break
   }
  }
  const index=x=>colors.includes(x)?colors.indexOf(x):colors.push(x)-1;
  const p=[index(ink),index(bg)];pairs.set(k,p);return p
 }
 const map={colors,pair};apMaps.set(id,map);return map
}
function apAscii(ch){
 if(/^[ -~]*$/.test(ch))return ch;
 if(/[─━–—]/.test(ch))return '-';
 if(/[│┃]/.test(ch))return '|';
 if(/[╭╮╰╯┌┐└┘├┤┬┴┼]/.test(ch))return '+';
 return ({'‹':'<','❯':'>','›':'>','→':'>','←':'<','↑':'^','↓':'v','▾':'v','✕':'x','×':'x','✓':'+','✔':'+','●':'*','○':'o','·':'.','…':'.','█':'#','░':'-','◆':'*','◇':'?','’':"'",'“':'"','”':'"'})[ch]||'*'
}
function apGrid(s,grid){
 const a=s.ap,st=apStyle(s),map=apPalette(st);
 s.apPaint=map;
 if(a){
  const offset=grid[0][2][4]==='skyline'||grid[0][2][4]==='asciiSky'?1:0;
  const i=apOptions.indexOf(a.item),top=Math.min(apOptions.length-6,Math.max(0,i-2));
  const line=(y,str,c=fg,bg=night,id='')=>{
   const text='│'+str.slice(0,70).padEnd(70)+'│';
   for(let j=0;j<72;j++)grid[y+offset][j+2]=[text[j],j===0||j===71?sky:c,bg,+(bg===cursorBG),id]
  };
  for(let y=5;y<=17;y++)line(y,'');
  for(const y of [5,17])for(let x=2;x<=73;x++)grid[y+offset][x]=[x===2?y===5?'╭':'╰':x===73?y===5?'╮':'╯':'─',sky,night,0,''];
  line(6,'  Appearance & accessibility'.padEnd(52)+(i+1)+' / '+apOptions.length,sky);
  for(let j=top;j<top+6;j++){
   const o=apOptions[j],on=j===i,v=on?a.value:apGet(s,o.id)??'Keep';
   line(7+j-top,(on?'  ❯ ':'    ')+o.name.padEnd(24)+(on?'‹ ':'  ')+v+(on?' ›':'')+(prefLocked(current(s),o.key)?'   Locked':''),on?sky:fg,on?cursorBG:night,'apRow:'+j)
  }
  line(13,'  '+a.item.help,dim);
  line(14,'  '+(st.light?'Mist':'Dark')+'  ·  '+st.mode+'  ·  '+(st.animate?'Motion on':'Static')+'  ·  Personal',mint);
  line(16,'  ↑ ↓ Select    ← → Preview    Enter Save    Esc Cancel',sky)
 }
 for(const row of grid)for(const cell of row){
  let [ch,c,h,b]=cell;
  if((st.high||st.mono)&&h===cursorBG){c=base;h=fg;b=1}
  if(st.mono){const inverse=c===base||h===fg;c=inverse?base:fg;h=inverse?fg:base}
  if(st.linear||s.apSmall)cell[6]=ch;
  if(st.glyphs==='ASCII')ch=apAscii(ch)+(cell[5]===2?' ':'');
  else if(st.glyphs==='Unicode'&&/[\ue000-\uf8ff]|\p{Co}/u.test(ch))ch='◆';
  if(!st.animate&&/[⠀-⣿]/.test(ch))ch='*';
  [cell[1],cell[2]]=map.pair(c,h);cell[0]=ch;cell[3]=st.bold?b:0
 }
 return grid
}
function apStatus(s){
 const v=current(s);
 if(!s.ap&&s.overlay==='approve')return 'Approval request. '+(['Allow once','Deny','Allow for session'][s.pick]||'No selection');
 if(!s.ap&&s.waiting)return 'Review needed. Tab to inspect.';
 return [s.ap?.item.name,s.ap?.value,s.overlay||s.gate!=='open'&&s.gate||v.status,s.notice].filter(Boolean).join(' · ')||'Ready'
}
function apText(s,grid){
 const lines=[];
 for(const [y,row] of grid.entries()){
  if(['skyline','asciiSky'].includes(row[2]?.[4])||s.ap&&(y<5||y>18))continue;
  let t=row.map(c=>c[6]??c[0]).join('').trim()
   .replace(/^[╭╰│]|[╮╯│]$/g,'').replace(/[─━]+/g,' ')
   .replace(/\p{Co}|[⠀-⣿▁-▟✻◆◇▾▸]/gu,' ').replace(/ +/g,' ').trim()
   .replace(/^❯ /,s.ap||s.overlay&&y<19?'Selected  ':'Prompt  ')
   .replace(/← →/g,'Left/Right').replace(/↑ ↓/g,'Up/Down').replace(/[‹›]/g,'');
  if(s.overlay==='approve'&&!s.ap&&y===16)t=s.details?'Space hides details. Esc returns to draft.':'Space shows details. Esc returns to draft.';
  if(s.ap&&y===18&&!/^[+╰]/.test(t))continue;
  if(!t||/^[+╭╮╰╯\- ]+$/.test(t))continue;
  if(s.overlay==='approve'&&!s.ap&&t.includes('Allow once')&&t.includes('Deny'))t='1 Allow once   2 Deny'+(s.details?'   3 Allow for session':'')+'. '+(s.pick<0?'No selection':'Selected '+(s.pick+1))+'. Enter to confirm.';
  if(apGet(s,'glyphs')==='ASCII')t=[...t].map(apAscii).join('');
  lines.push(t)
 }
 return lines.join('\n')
}
