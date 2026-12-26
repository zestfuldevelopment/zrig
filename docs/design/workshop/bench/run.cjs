const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const tasks=require('./tasks.cjs'),{digest,score}=require('./meter.cjs');
const root=path.join(__dirname,'..'),out=path.join(__dirname,'results');fs.mkdirSync(out,{recursive:true});
const names=[...fs.readFileSync(path.join(root,'build.cjs'),'utf8').split('const core=')[1].split('\n')[0].matchAll(/read\('([\w-]+).js'\)/g)].map(m=>m[1]);
const read=name=>fs.promises.readFile(path.join(root,'src',name+'.js'),'utf8');
const system='Maintain the zrig workshop. Repair only the reported defect. Keep unrelated interactions unchanged. Run the behavioral checks before reporting completion.';
const tools=['grep','read','test','edit','editAndTest'];
const prefix=JSON.stringify({system,tools})+'\n';
// Fixed replay tariff, USD per million proxy units. Not a provider quote.
const prices={cacheRead:0.2,cacheWrite:2.5,freshInput:2,output:8};
const units=t=>Math.ceil(Buffer.byteLength(t)/4);
function check(source){
 const batch=new Function(source+'\nreturn ['+tasks.map(t=>'()=>('+t[4]+')').join(',\n')+']')();
 return batch.map((f,i)=>{try{return !!f()}catch{return false}})
}
const variants=['serial','frozen','digest','batched'];
async function main(){
 const files=Object.fromEntries(await Promise.all(names.map(async n=>[n,await read(n)])));
 const render=(name,code)=>names.map(n=>n===name?code:files[n]).join('\n');
 const report={mode:'Known-patch replay · estimated four-byte units · no model',prices,variants:{}};
 for(const variant of variants){
  const runs=[],frozen=variant!=='serial',compact=['digest','batched'].includes(variant),batch=variant==='batched';
  for(const [i,[file,objective,correct,bug]] of tasks.entries()){
   const id=String(i+1).padStart(2,'0'),calls=[];
   assert(files[file].includes(correct),objective);
   let work=files[file].replace(correct,()=>bug),history='Repair '+objective+' in '+file+'.js\n',previous='';
   function call(actions){
    const turn=calls.length+1,meta='step '+turn+'\n';
    const prompt=frozen?prefix+history+meta:meta+prefix+history;
    if(previous&&frozen)assert(prompt.startsWith(previous),'prefix changed');
    const text=JSON.stringify(actions),input=units(prompt),cacheRead=frozen?units(previous):0;
    const c={model:'scripted-reference-v1',call:id+'-'+turn,turn,input,cacheRead,cacheWrite:input-cacheRead,freshInput:0,output:units(text),newBytes:Buffer.byteLength(prompt)-Buffer.byteLength(previous)};
    c.usd=Object.keys(prices).reduce((n,k)=>n+c[k]*prices[k]/1e6,0);
    calls.push(c);previous=prompt;history+=meta+text+'\n'
   }
   function test(phase){
    const results=check(render(file,work)),log=results.map((ok,j)=>(ok?'PASS ':'FAIL ')+tasks[j][1]).join('\n');
    const rel='results/'+variant+'-'+id+'-'+phase+'.log';fs.writeFileSync(path.join(__dirname,rel),log+'\n');
    history+=(compact?digest('test',log,rel):log)+'\n';
    return results
   }
   call(['test']);assert.equal(test('before')[i],false,'Mutation not detected: '+objective);
   const grep=async()=>digest('grep',(await read(file)).split('\n').filter(l=>l.includes(correct)).map(l=>l.replace(correct,()=>bug)).join('\n'));
   const excerpt=async()=>{const pos=work.indexOf(bug);return digest('read',work.slice(Math.max(0,pos-500),pos+600))};
   if(batch){call(['grep','read']);history+=(await Promise.all([grep(),excerpt()])).join('\n')+'\n'}
   else{call(['grep']);history+=await grep()+'\n';call(['read']);history+=await excerpt()+'\n'}
   call([batch?'editAndTest':'edit',{from:bug,to:correct}]);
   const start=files[file].indexOf(correct);assert.equal(work.slice(start,start+bug.length),bug);
   work=work.slice(0,start)+correct+work.slice(start+bug.length);history+='Patch applied\n';
   if(!batch)call(['test']);
   const accepted=test('after').every(Boolean)&&work===files[file];call([accepted?'accepted':'failed']);
   runs.push({id,objective,accepted,calls})
  }
  const metrics=score(runs),all=runs.flatMap(r=>r.calls);
  metrics.incrementalWritesMatch=all.every(c=>Math.abs(c.cacheWrite-c.newBytes/4)<1);
  report.variants[variant]=metrics;
  fs.writeFileSync(path.join(out,variant+'.json'),JSON.stringify(runs,null,2)+'\n')
 }
 assert.equal(report.variants.batched.accepted,20);
 assert(report.variants.batched.medianTurns<report.variants.serial.medianTurns);
 assert(report.variants.frozen.incrementalWritesMatch);
 assert.equal(score([{id:1,accepted:false,calls:[{call:1,turn:1,model:'a',cacheRead:1,cacheWrite:1,freshInput:1,output:1,usd:1}]}]).usdPerAccepted,null);
 fs.writeFileSync(path.join(out,'summary.json'),JSON.stringify(report,null,2)+'\n');console.log(JSON.stringify(report,null,2))
}
main().catch(e=>{console.error(e);process.exitCode=1})
