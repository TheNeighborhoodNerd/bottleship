#!/usr/bin/env python3
"""Builds Rainbow Vomit's unicorn sheet, themes/glitter/art/glitter-3-unicorn.webp
(#478; the drawing as the owner finished it, 2026-12-09).

  python3 scripts/glitter_unicorn_sheet.py unicorn-mouth-fixed.html

The input is the owner's unicorn page: its frames are in it, as pictures in
the page. Only the 17 frames the scene shows are kept (standing and
blinking, turning queasy, throwing up), and each is mended the same way:

  - the pocket between the rump and the inside of the tail was painted
    white (an old checkerboard): it is made see-through, and the line's
    soft edge there becomes plain ink, so the background shows;
  - every half-clear grey pixel on the outline is ink over white: it
    becomes ink alone, so there is no light halo on the dark colour sets;
  - the mane and tail (each patch of colour that holds red, green or blue;
    the gold horn holds none) take the theme's rainbow (--scene-rainbow-a
    to e, the same in every colour set) in place of plain red, orange,
    yellow, green and blue. Each pixel is matched as one or two bands plus
    light or shade, so the lines and the soft edges stay as drawn.

The frames are laid six to a row, 356 x 356 each, in the order of FRAMES
below (static/shell.js names them the same way), and saved as one WebP at
quality 86 (about 350 KB; scene.rs allows 512 KB). Needs Python 3 with
numpy and Pillow. Run it on a build computer, never on the Pi.
"""
import base64, io, itertools, re, sys
from collections import deque

import numpy as np
from PIL import Image

# The drawing's frame numbers the scene uses, in the sheet's order.
FRAMES = [0, 1, 49, 6, 34, 16, 35, 17, 36, 7, 37, 18, 38, 19, 39, 8, 10]
SIZE, COLUMNS = 356, 6
OUT = "themes/glitter/art/glitter-3-unicorn.webp"

REF=np.array([[250,34,52],[252,141,1],[252,229,10],[71,198,43],[1,107,223]],float)/255
TGT=np.array([[0xff,0x2d,0x95],[0xff,0x8a,0x1c],[0xff,0xe1,0x4d],[0x2e,0xe6,0xa6],[0x2e,0xc5,0xff]],float)/255
def light(p): return p[3]>0 and min(p[:3])>=170 and max(p[:3])-min(p[:3])<=25
def flood(a,pred,seeds,conn8=False):
    h,w,_=a.shape; seen=np.zeros((h,w),bool); q=deque()
    for x,y in seeds:
        if pred(a[y,x]) and not seen[y,x]: seen[y,x]=1; q.append((x,y))
    nb=[(1,0),(-1,0),(0,1),(0,-1)]+([(1,1),(1,-1),(-1,1),(-1,-1)] if conn8 else [])
    while q:
        x,y=q.popleft()
        for dx,dy in nb:
            nx,ny=x+dx,y+dy
            if 0<=nx<w and 0<=ny<h and not seen[ny,nx] and pred(a[ny,nx]): seen[ny,nx]=1; q.append((nx,ny))
    return seen
def dilate(m,r):
    out=m.copy()
    for _ in range(r):
        o=out.copy(); o[1:]|=out[:-1]; o[:-1]|=out[1:]; o[:,1:]|=out[:,:-1]; o[:,:-1]|=out[:,1:]; out=o
    return out
def fix_hole(a):
    seeds=[(258,190),(262,200),(255,210),(260,195),(256,185),(262,215)]
    m=flood(a,light,seeds)
    if m.sum()==0:
        # already see-through: take the clear pocket, to clean its edge
        m=flood(a,lambda q:q[3]<=40,seeds)
        if m.sum()==0 or m.sum()>2000: return a,0
    assert m.sum()<2000, m.sum()
    ys,xs=np.nonzero(m); assert 240<=xs.min() and xs.max()<=275 and 170<=ys.min() and ys.max()<=256,(xs.min(),xs.max(),ys.min(),ys.max())
    a=a.copy(); a[m,3]=0
    ring=dilate(m,2)&~m
    rgb=a[...,:3]; L=rgb.mean(-1); sat=rgb.max(-1)-rgb.min(-1)
    r=ring&(sat<40)&(a[...,3]>0)&(L>60)
    # un-composite black ink over white
    alpha=np.clip(1-L/255,0,1)
    a[r,3]=a[r,3]*alpha[r]; a[r,:3]=0
    return a,int(m.sum())
def ink_edges(a):
    # the drawing's outer edge is its black outline: a half-clear grey pixel
    # there is ink over white, so it becomes ink alone (no halo on dark sets)
    a=a.copy(); rgb=a[...,:3]; L=rgb.mean(-1); sat=rgb.max(-1)-rgb.min(-1)
    e=(a[...,3]>0)&(a[...,3]<250)&(sat<40)
    a[e,3]=a[e,3]*np.clip(1-L[e]/255,0,1); a[e,:3]=0
    return a
def mane_mask(a):
    rgb=a[...,:3]/255; mx=rgb.max(-1); mn=rgb.min(-1); s=(mx-mn)/np.maximum(mx,1e-6)
    col=(a[...,3]>0)&(s>0.35)&(mx>0.12)
    # label components (8-conn) of coloured pixels
    h,w=col.shape; lab=np.zeros((h,w),int); n=0; keep=np.zeros((h,w),bool)
    # hue classes for checking
    d=((rgb[...,None,:]-REF[None,None])**2).sum(-1); near=d.argmin(-1)
    for y in range(h):
        for x in range(w):
            if col[y,x] and not lab[y,x]:
                n+=1; q=deque([(x,y)]); lab[y,x]=n; pts=[]
                while q:
                    cx,cy=q.popleft(); pts.append((cx,cy))
                    for dx in (-1,0,1):
                        for dy in (-1,0,1):
                            nx,ny=cx+dx,cy+dy
                            if 0<=nx<w and 0<=ny<h and col[ny,nx] and not lab[ny,nx]: lab[ny,nx]=n; q.append((nx,ny))
                ys=[p[1] for p in pts]; xs=[p[0] for p in pts]
                bands=set(near[ys,xs][s[ys,xs]>0.6].tolist())
                if len(pts)>30 and len(bands & {0,3,4})>=2:
                    keep[ys,xs]=True
    return keep
def recolor(a,m):
    p=a[m][:,:3]/255  # N,3
    best=np.full(len(p),1e9); out=np.zeros_like(p)
    one=np.ones(3)
    combos=[(i,) for i in range(5)]+list(itertools.combinations(range(5),2))
    for c in combos:
        A=np.stack([REF[i] for i in c]+[one],1)  # 3 x k+1
        coef,_,_,_=np.linalg.lstsq(A,p.T,rcond=None)  # k+1,N
        coef[:-1]=np.clip(coef[:-1],0,1.3); coef[-1]=np.clip(coef[-1],-1,1)
        rec=(A@coef).T; err=((rec-p)**2).sum(1)
        T=np.stack([TGT[i] for i in c]+[one],1); new=(T@coef).T
        better=err<best-1e-4 if len(c)>1 else err<best
        best=np.where(better,err,best); out=np.where(better[:,None],new,out)
    a=a.copy(); a[m,:3]=np.clip(out,0,1)*255
    return a

def frames(page):
    """The page's frames, in its own order, as RGBA arrays."""
    text = open(page, encoding="utf-8").read()
    start = text.index("const frames=[")
    end = text.index("].map(", start)
    found = re.findall(r'"data:image/[a-z]+;base64,([^"]*)"', text[start:end])
    return [
        np.array(Image.open(io.BytesIO(base64.b64decode(data))).convert("RGBA")).astype(float)
        for data in found
    ]


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    drawn = frames(sys.argv[1])
    sheet = Image.new("RGBA", (SIZE * COLUMNS, SIZE * 3), (0, 0, 0, 0))
    for place, number in enumerate(FRAMES):
        a, _ = fix_hole(drawn[number])
        a = ink_edges(a)
        a = recolor(a, mane_mask(a))
        picture = Image.fromarray(a.round().astype(np.uint8), "RGBA")
        assert picture.size == (SIZE, SIZE), picture.size
        sheet.alpha_composite(picture, ((place % COLUMNS) * SIZE, (place // COLUMNS) * SIZE))
    sheet.save(OUT, quality=86, method=6, alpha_quality=90)
    print(OUT)


if __name__ == "__main__":
    main()
