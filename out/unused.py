# unused.py <log>: takes out the items rustc says are never used, by their line (the tree must be the one it read)
import re,sys,os,collections; sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from rs import *
L=open(sys.argv[1]).read().split('\n'); out=collections.defaultdict(dict); i=0
KEEP={'base_said'}
while i<len(L):
    m=re.match(r'^(?:warning|error): (.*(?:never used|never read|never constructed).*)$',L[i])
    if m:
        names=set(re.findall(r'`(\w+)`',m[1])); f=None; j=i+1
        kind='field' if 'never read' in m[1] else 'item'
        while j<len(L) and not re.match(r'^(warning|error)',L[j]) :
            x=re.match(r'\s*--> (crates/\S+?):(\d+)',L[j])
            if x and f is None: f=x[1]
            x=re.match(r'^(\d+)\s*\|(.*)$',L[j])
            if x and '^' in L[j+1]:
                d=re.search(r'\b(?:fn|const|static|struct|enum|trait|type) (\w+)',x[2]) if kind=='item' else re.search(r'^\s*(?:pub(?:\([^)]*\))? )?(\w+):',x[2])
                if d and d[1] not in KEEP: out[f][int(x[1])]=(kind,d[1])
            j+=1
    i+=1
for f,ds in out.items():
    for n,(k,name) in sorted(ds.items(),reverse=True):
        s=open(f).read(); ls=s.split('\n'); 
        if k=='field': print('FIELD',f,n,name,ls[n-1].strip()); continue
        c=[k for k in range(1,len(ls)+1) if re.match(r'^\s*(pub(\([^)]*\))? )?(async )?(fn|const|static|struct|enum|trait|type) '+name+r'\b',ls[k-1])]; c.sort(key=lambda k:abs(k-n)); assert c and abs(c[0]-n)<15,(f,n,name,c); n=c[0]
        off=sum(len(x)+1 for x in ls[:n-1]); m=re.search(r'\b'+name+r'\b',s[off:])
        a=start_of(s,off+m.start()); b=end_of(s,off+m.end())
        while s[b:b+1]=='\n': b+=1
        pre=s[:a].rstrip('\n'); rest=s[b:]; closes=rest.lstrip(' \t').startswith('}')
        open(f,'w').write(pre+('\n' if closes or pre.endswith('{') else '\n\n')+rest); print('rm',f,name)
