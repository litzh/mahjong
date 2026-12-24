"""本机牌桌的常驻 M13-A 推理进程。请求只含当前行动者视图，首改状态由牌桌保存。"""
import json
from pathlib import Path
import sys

import numpy as np
import torch

from bridge import INPUT
from general_collect import actions, proposals
from ppo import sha
from reliable_collect import setup, tools_for
from reliable_fit import Gate, SPEC, hashes, observations
from small_data import read, require

FREEZE = "8ee600a1664787b0b45ef069cfbce7a312cc3a74ba116558dd644faecf949d61"


def load(root):
    require(sha(root/'freeze.json')==FREEZE,'需要 M13-A 正式冻结版本')
    record = read(root/'freeze.json')
    path = root/'pure/model.pt'
    require(record['design']==setup(root) and record['spec']==SPEC and
            sha(path)==record['pure']['model'] and hashes(root,'pure')==record['pure']['sources_sha'],
            'M13-A 模型或训练来源变化')
    obj = torch.load(path,map_location='cpu',weights_only=True)
    require(obj['arm']=='pure' and obj['spec']==SPEC and obj['design']==record['design'],
            'M13-A 权重信息不符')
    return *tools_for(root),Gate(obj['params'])


@torch.inference_mode()
def choose(models,request):
    nets,prior,model = models
    x = np.array(request['x'],dtype=np.uint8).reshape(1,INPUT)
    logits = nets[0](torch.from_numpy(x))[0].numpy()
    a = logits.argmax(1)
    if request['used']:
        return int(a[0]),False
    if actions(x)[0,:,8].any():
        if request['hu'] is None:
            return int(a[0]),False
        alt,facts = request['hu']
        b,f = np.array([alt]),np.array([facts])
    else:
        b = proposals(nets,x,logits,a)[0]
        f = np.zeros((1,25),np.int64)
    gap = logits[0,a]-logits[0,b]
    old = prior.choices(x,a,b,gap,f)
    change = bool(model.take(observations(x,a,b,gap,f,old))[0])
    return int(b[0] if change else a[0]),change


if __name__=='__main__':
    torch.set_num_threads(1)
    models = load(Path(sys.argv[1]))
    print('M13-A',flush=True)
    for line in sys.stdin:
        print(json.dumps(choose(models,json.loads(line))),flush=True)
