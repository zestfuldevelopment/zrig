// In-process workshop authority. A single serial owner linearizes allocations.
// No remote leases, durable journal or crash recovery are implied.
function allocationOwner(ceiling){
 if(!Number.isSafeInteger(ceiling)||ceiling<0)throw RangeError('Invalid ceiling');
 const reservations=new Map(),completed=new Map();
 let available=ceiling,spent=0,online=true;
 function reserve(id,amount){
  if(typeof id!=='string'||!id||!Number.isSafeInteger(amount)||amount<0||completed.has(id))return false;
  if(reservations.has(id))return reservations.get(id)===amount;
  if(!online||amount>available)return false;
  reservations.set(id,amount);available-=amount;return true
 }
 function settle(id,actual){
  if(completed.has(id))return completed.get(id)===actual;
  const amount=reservations.get(id);
  if(amount==null||!Number.isSafeInteger(actual)||actual<0||actual>amount)return false;
  reservations.delete(id);completed.set(id,actual);available+=amount-actual;spent+=actual;return true
 }
 return {reserve,settle,connected:value=>{online=!!value},snapshot:()=>({ceiling,available,spent,reserved:ceiling-spent-available,online})}
}
