"""按本座可见信息拆分例外。原墙、条件续打与额外筛查分别统计。"""
import time
import numpy as np

from bridge import dump
from ppo import sha
from simple_eval import ci_metrics,decisions,label_groups
from simple_replay import EXTRA_COUNT,N,load_replay
from simple_walls import DRAWS,START,WALLS,parser,read,require,setup
from three_fit import load_three


def verify_origin(root,d,z):
    st=read(root/'summary.json')
    path=root/'predictions.npz'
    require(st['rule']==sha(root/'rule.json') and st['predictions']==sha(path),"原墙预测变化")
    with np.load(path) as p:
        mask=p['held']>=3
        np.testing.assert_array_equal(d['ids'],p['ids'][mask])
        for name in ('initial','held','opened','base','ten','simple'):
            np.testing.assert_array_equal(z[name],p[name][mask])
        for j,k in enumerate(('gang','keep')):
            np.testing.assert_array_equal(d['out'][:,0,j,1],p[k][mask])
    return st


def grouped(d,z,kind,draws=DRAWS):
    groups=label_groups(z)
    ids=d['ids']
    walls,indices=np.unique(ids[:,0],return_inverse=True)
    total=WALLS if kind=='future' else EXTRA_COUNT
    require(len(walls)<=total and len(ids)==len(np.unique(ids[:,:2],axis=0)),"子组起点重复")
    if kind=='opened':
        require(groups['start3_open'].all(),"未开口样本混入验证")
        groups={'start3_open':groups['start3_open']}
    else:
        require((walls>=START).all() and (walls<START+WALLS).all(),"自然场越界")
        for key in ('start3_open','later3'):
            first=ids[:,0]<START+WALLS//2
            groups[key+'_first']=groups[key]&first
            groups[key+'_second']=groups[key]&~first
    # 对下列所有分组均直接比较开启 M7 的两支，含正式策略完全不干预的局面。
    raw=d['out'][:,:,0,1,0]-d['out'][:,:,1,1,0]
    require(raw.shape==(len(ids),N),"缺少配对未来")
    means=raw.mean(1)/6.
    original=raw[:,0]/6.
    results={}
    metrics={}
    def aggregate(y):
        return np.bincount(indices,weights=y,minlength=len(walls))
    def add(name,y,mask):
        metrics[name]=(aggregate(y*mask),aggregate(mask))
    for key,m in groups.items():
        if not m.any():
            results[key]=dict(n=0)
            continue
        results[key]=dict(n=int(m.sum()),walls=len(np.unique(ids[m,0])),
                a_keep=int(z['base'][m].sum()),m10_keep=int(z['ten'][m].sum()),
                m11_keep=int(z['simple'][m].sum()),prior=int((ids[m,6]==1).sum()),
                flip=int(((raw[m].min(1)<0)&(raw[m].max(1)>0)).sum()))
        u=key+'_'
        for label,y in [('original',original),('mean',means)]:
            add(u+label,y,m)
            add(u+label+'_m11_m10',y*(z['ten'].astype(int)-z['simple']),m)
            add(u+label+'_m11_m7',y*(z['base'].astype(int)-z['simple']),m)
        add(u+'gang_m7',means*z['base'],m)
        add(u+'keep_m7',-means*~z['base'],m)
        add(u+'keep_m11',-means*~z['simple'],m)
        add(u+'gang_m11',means*z['simple'],m)
        add(u+'gang_a_keep',means,m&z['base'])
        add(u+'gang_a_gang',means,m&~z['base'])
        for j,label in [(1,'hu'),(2,'gold'),(5,'dealt_in')]:
            rate=(d['out'][:,:,0,1,j]-d['out'][:,:,1,1,j]).mean(1)*100.
            add(u+'pp_'+label,rate,m)
    ci=ci_metrics(metrics,draws,extra_zeros=total-len(walls))
    for key,g in results.items():
        if g['n']:
            g['ci']={name:ci[key+'_'+name] for name in [
                'original','mean','original_m11_m10','original_m11_m7','mean_m11_m10',
                'mean_m11_m7','gang_m7','keep_m7','keep_m11','gang_m11','gang_a_keep',
                'gang_a_gang','pp_hu','pp_gold','pp_dealt_in']}
    result=dict(groups=results,count=len(ids),distinct=len(walls),draws=draws)
    if kind=='future':
        # 每一面未触发墙仍贡献四个座次，不影响分子。
        def whole(y):
            v=aggregate(y)
            return np.bincount((walls-START).astype(int),weights=v,minlength=WALLS),np.full(WALLS,4)
        change=means*(z['base'].astype(int)-z['simple'])
        cmp=means*(z['ten'].astype(int)-z['simple'])
        result['whole']=ci_metrics(dict(m11_m7=whole(change),m11_m10=whole(cmp),
            except_open_m7=whole(-change*groups['start3_open']),
            except_open_keep=whole(-means*groups['start3_open']),
            extend_later_gang=whole(means*z['base']*groups['later3']),
            extend_later_keep=whole(-means*~z['base']*groups['later3'])),draws)
    return result


def run(args):
    setup(args)
    root=args.root
    obj,_=load_three(args.ten)
    for kind in args.groups:
        t=time.monotonic()
        d,st=load_replay(root,kind)
        z=decisions(d,obj)
        if kind=='future':
            base=verify_origin(root,d,z)
        r=grouped(d,z,kind)
        if kind=='future':
            for k in ('start3','later3','start4','later4','from4','disagree'):
                require(base['summary']['counts'][k]==r['groups'][k]['n'],"专项与原墙分组不一致")
        dump(root/(kind+'-summary.json'),dict(rule=sha(root/'rule.json'),summary=r,
              source=sha(root/kind/'done.json'),seconds=time.monotonic()-t))
        for k,g in r['groups'].items():
            if g['n']:
                print(k,g['n'],round(g['ci']['original']['mean'],3),g['ci']['mean'])
        if kind=='future':
            print('whole',r['whole']['m11_m10'],r['whole']['m11_m7'])


if __name__=='__main__':
    p=parser()
    p.add_argument('groups',nargs='+',choices=('future','opened'))
    run(p.parse_args())
