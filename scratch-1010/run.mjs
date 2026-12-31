// node run.mjs <koboldcpp url> <first seed> <last seed> [wordings] : appends to results.jsonl, skips what is there
import {readFileSync,appendFileSync,existsSync} from 'node:fs';
const [,,L,a,z,only]=process.argv;const f='results.jsonl';
const done=new Set(existsSync(f)?readFileSync(f,'utf8').trim().split('\n').filter(Boolean).map(l=>{const r=JSON.parse(l);return r.scene+r.wording+r.seed}):[]);
const P=JSON.parse(readFileSync(process.env.PROMPTS??'prompts.json')).filter(p=>!only||only.split(',').includes(p.wording));
for(let s=+a;s<=+z;s++)for(const p of P){if(done.has(p.scene+p.wording+s))continue;
 const g=await fetch(L+'/api/v1/generate',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({...p.body,sampler_seed:s})});
 const j=await g.json();const text=j.results?.[0]?.text;if(text===undefined){console.log('ERROR',JSON.stringify(j));process.exit(1)}
 appendFileSync(f,JSON.stringify({scene:p.scene,wording:p.wording,seed:s,text:text.trim()})+'\n')}
console.log('done');
