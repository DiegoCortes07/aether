# Reads the conversations of agents in a machine of the person. It writes nothing and starts nothing else.
# Arguments, which Aether checked: list|read, program or «any», session or «-», first entry (0: the last ones), how many,
# and the accounts where Aether works there. Lines that are only a comment are not sent.
main() {
cd /
JS=$(cat <<'AETHER_JS'
const fs=require('fs'),path=require('path'),home=require('os').homedir();
const [who,op,program,id,from,count]=process.argv.slice(1);
// Each place, and how many folders down its files may be.
const places={claude:[['.claude/projects',1]],codex:[['.codex/sessions',3]],
pi:[['.gentle-shell/agent/sessions',1],['.pi/agent/sessions',1]],agy:[['.gemini/antigravity-cli/brain',3]]};
const found=[];
let seen=0;
const walk=(kind,dir,down)=>{
let rows=[];
try{rows=fs.readdirSync(dir,{withFileTypes:true})}catch{return}
for(const row of rows){
if(++seen>20000)return;
const at=path.join(dir,row.name);
// A link is neither: it is not followed.
if(row.isDirectory()){if(down)walk(kind,at,down-1);continue}
if(!row.isFile()||!row.name.endsWith('.jsonl'))continue;
const name=row.name.slice(0,-6);
if(kind=='agy'&&name!='transcript')continue;
const sid=kind=='agy'?at.split(path.sep).at(-4):kind=='codex'?name.slice(-36):name.split('_').pop();
if(/^[\w.-]{4,100}$/.test(sid))try{const s=fs.statSync(at);found.push({kind,at,sid,time:Math.round(s.mtimeMs),size:s.size})}catch{}
}};
for(const kind in places)if(program=='any'||program==kind)for(const [dir,down] of places[kind])walk(kind,path.join(home,dir),down);
found.sort((a,b)=>b.time-a.time);
const brief=(t,n)=>t.length>n?t.slice(0,n)+'…':t;
// What somebody said, and the names of the tools, never what these got or gave.
const said=line=>{
let o;try{o=JSON.parse(line)}catch{return}
if(!o||o.isMeta||o.isSidechain)return;
const m=o.message||o.payload||o;
const role=m.role||{USER_INPUT:'user',PLANNER_RESPONSE:'assistant'}[o.type];
if(role!='user'&&role!='assistant')return;
const all=typeof m.content=='string'?[{text:m.content}]:Array.isArray(m.content)?m.content:[];
let text=all.map(p=>p.type=='tool_use'||p.type=='toolCall'?'['+p.name+']':typeof p.text=='string'&&p.type!='thinking'?p.text:'').filter(Boolean).join('\n').trim();
text=(text.match(/<USER_REQUEST>([^]*?)<\/USER_REQUEST>/)||[,text])[1].trim();
if(text)return{who:role,at:o.timestamp||o.created_at,text};
};
const say=o=>console.log(JSON.stringify({aether:1,who:+who,...o}));
if(op=='list'){
const rows=found.slice(0,+count).map(f=>{
let title,cwd;
try{
const fd=fs.openSync(f.at,'r'),b=Buffer.alloc(65536),n=fs.readSync(fd,b,0,65536,0);
fs.closeSync(fd);
for(const line of b.toString('utf8',0,n).split('\n')){
if(!cwd)try{const o=JSON.parse(line);cwd=o.cwd||o.payload&&o.payload.cwd}catch{}
const e=said(line);
if(!title&&e&&e.who=='user'&&!/^[<#]/.test(e.text))title=e.text;
if(title&&cwd)break;
}}catch{}
if(typeof cwd!='string')cwd='';
if(cwd==home||cwd.startsWith(home+'/'))cwd='~'+cwd.slice(home.length);
return{source:f.kind,id:f.sid,time:f.time,cwd:brief(cwd,200),title:brief(title||'',200)};
});
say({found:found.length,rows});
}else{
const f=found.find(f=>f.sid==id);
if(!f)say({});
else if(f.size>268435456)say({large:1});
else{
const all=[];let n=0;
const first=+from,many=+count;
require('readline').createInterface({input:fs.createReadStream(f.at)}).on('line',l=>{
const e=said(l);
if(!e)return;
n++;
if(first&&(n<first||n>=first+many))return;
all.push({n,...e,text:brief(e.text,1500)});
if(all.length>many)all.shift();
}).on('close',()=>say({source:f.kind,time:f.time,total:n,entries:all}));
}}
AETHER_JS
)
N=$(command -v node) || { echo '{"aether":1,"node":0}'; return; }
at=0 me=$(id -un)
for u in "$me" "${@:6}"; do
at=$((at+1))
if [ $at = 1 ]; then as=(env)
elif [ "$u" = "$me" ]; then continue
else as=(sudo -n -H -u "$u"); fi
# With the permissions of that account and no others.
timeout 12 "${as[@]}" "$N" -e "$JS" -- "$at" "${@:1:5}" </dev/null 2>/dev/null || echo "{\"aether\":1,\"who\":$at,\"closed\":1}"
done
}
main "$@"
