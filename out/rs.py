"""Small Rust surgery: rm(path, 'fn name' | 'impl Render for X' | 'const X' | 'struct X' | 'enum X', nth=0)."""
import re
def skip(s,i):
    """end of a string/char/comment starting at i, else i"""
    if s.startswith('//',i):
        j=s.find('\n',i); return len(s) if j<0 else j
    if s.startswith('/*',i): return s.index('*/',i)+2
    m=re.match(r'b?r(#*)"',s[i:i+12])
    if m and (i==0 or not (s[i-1].isalnum() or s[i-1]=='_')):
        end='"'+m[1]; return s.index(end,i+m.end())+len(end)
    if s[i]=='"':
        j=i+1
        while s[j]!='"': j+=2 if s[j]=='\\' else 1
        return j+1
    if s[i]=="'":
        m=re.match(r"'(\\.[^']*|[^\\'])'",s[i:i+14])
        if m: return i+m.end()
    return i
def end_of(s,i):
    """end of the item starting at i: its matching brace, or ; at depth 0"""
    d=0
    while True:
        k=skip(s,i)
        if k!=i: i=k; continue
        c=s[i]
        if c in '([{': d+=1
        elif c in ')]}':
            d-=1
            if d==0 and c=='}': return i+1
        elif c==';' and d==0: return i+1
        i+=1
def start_of(s,i):
    """start of the line of i, its docs and attributes with it"""
    i=s.rfind('\n',0,i)+1
    while i>0:
        p=s.rfind('\n',0,i-1)+1
        l=s[p:i].strip()
        if l.startswith('///') or l.startswith('#[') : i=p
        else: break
    return i
def find(s,what,nth=0):
    ms=[m for m in re.finditer(r'(?m)^[ \t]*(pub(\([a-z: ]+\))? )?(async )?'+re.escape(what)+r'\b',s)]
    return ms[nth]
def span(s,what,nth=0):
    m=find(s,what,nth); return start_of(s,m.end()-1),end_of(s,m.end())
def rm(path,*whats):
    s=open(path).read()
    for w in whats:
        n=0
        if isinstance(w,tuple): w,n=w
        try: a,b=span(s,w,n)
        except IndexError: print('NOT FOUND',path,w); continue
        while s[b:b+1]=='\n': b+=1
        # keep one blank line between items unless at the end of a block
        pre=s[:a].rstrip('\n'); rest=s[b:]
        closes=rest.lstrip(' \t').startswith('}')
        s=pre+('\n' if closes or pre.endswith('{') else '\n\n')+rest
    open(path,'w').write(s)
def edit(path,*pairs):
    s=open(path).read()
    for a,b in pairs:
        if a not in s: print('NO MATCH',path,repr(a[:90])); continue
        s=s.replace(a,b)
    open(path,'w').write(s)
def get(path,what,nth=0):
    s=open(path).read(); a,b=span(s,what,nth); return s[a:b]
def arm_end(s,i):
    """end of an expression: , or } at depth 0 (a block arm ends at its brace)"""
    d=0; first=True
    while True:
        k=skip(s,i)
        if k!=i: i=k; continue
        c=s[i]
        if c in '([{': d+=1
        elif c in ')]}':
            if d==0: return i
            d-=1
        elif c==',' and d==0: return i
        i+=1
def collapse(path,*names):
    """match <name> { true => A, false => B } becomes A"""
    s=open(path).read(); n=0
    for name in names:
        while True:
            i=s.find('match %s {'%name)
            if i<0: break
            o=i+len('match %s '%name); e=end_of(s,o)
            body=s[o+1:e-1]
            m=re.search(r'\btrue\s*=>\s*',body)
            a=m.end(); b=arm_end(body+',',a)
            s=s[:i]+body[a:b].rstrip()+s[e:]; n+=1
    open(path,'w').write(s); print(path,'collapsed',n)
KEEP=set()
