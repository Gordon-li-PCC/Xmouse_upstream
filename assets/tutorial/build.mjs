import {readFile,writeFile} from 'node:fs/promises';
import {fileURLToPath} from 'node:url';
import path from 'node:path';
const dir=path.dirname(fileURLToPath(import.meta.url));
const names=['logo','login','code','home','settings','walk','vehicle','test'];
const assets=Object.fromEntries(await Promise.all(names.map(async n=>[n,'data:image/png;base64,'+(await readFile(path.join(dir,'assets',n+'.png'))).toString('base64')])));
let template=await readFile(path.join(dir,'index.template.html'),'utf8');
for(const [marker,content] of [
  ['CSS',await readFile(path.join(dir,'style.css'),'utf8')],
  ['ASSETS','const ASSETS = '+JSON.stringify(assets)+';'],
  ['STEPS',await readFile(path.join(dir,'steps.js'),'utf8')],
  ['APP',await readFile(path.join(dir,'app.js'),'utf8')]
]) template=template.replace('/*__'+marker+'__*/',()=>content);
await writeFile(path.join(dir,'X流柄-Web互动教程.html'),template,'utf8');
console.log('Built self-contained HTML: '+Buffer.byteLength(template)+' bytes');
