"""crates/core/data/world.bin, the countries of the map of a database, from Natural Earth 1:50m (public domain):
python3 world.py ne_50m_admin_0_countries.geojson crates/core/data/world.bin"""
import json,struct,math,sys
g=json.load(open(sys.argv[1])); 
def dp(p,e):
    keep=[False]*len(p);keep[0]=keep[-1]=True;st=[(0,len(p)-1)]
    while st:
        a,b=st.pop();m=0;k=-1;(x1,y1),(x2,y2)=p[a],p[b];dx,dy=x2-x1,y2-y1;L=math.hypot(dx,dy)
        for i in range(a+1,b):
            x,y=p[i];d=abs(dy*(x-x1)-dx*(y-y1))/L if L>1e-9 else math.hypot(x-x1,y-y1)
            if d>m:m=d;k=i
        if m>e:keep[k]=True;st+=[(a,k),(k,b)]
    return [q for q,k in zip(p,keep) if k]
out=[];pts=0
def ring(r):
    global pts
    xs=[q[0] for q in r];ys=[q[1] for q in r]
    if (max(xs)-min(xs))*(max(ys)-min(ys))<0.02: return
    r=[(q[0],q[1]) for q in r]
    mid=max(range(len(r)),key=lambda i:math.hypot(r[i][0]-r[0][0],r[i][1]-r[0][1]))
    s=dp(r[:mid+1],0.04)[:-1]+dp(r[mid:],0.04)
    if len(s)<4: return
    pts+=len(s);out.append(s)
for f in g['features']:
    c=f['geometry'];ps=[c['coordinates']] if c['type']=='Polygon' else c['coordinates']
    for p in ps:
        for r in p[:1]: ring(r)
b=bytearray(struct.pack('<H',len(out)))
for r in out:
    b+=struct.pack('<H',len(r))
    for x,y in r: b+=struct.pack('<hh',round(x/180*32767),round(y/90*32767))
open(sys.argv[2],'wb').write(b);print(len(out),pts,len(b))
