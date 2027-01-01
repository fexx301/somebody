#!/bin/bash
# Sends the test card's coin back to your own wallet. It cannot go anywhere else: the chain only allows the address inside the card.
# "check" looks without sending anything. Only you should run "send".
cd "$(dirname "$0")" || exit 1
python3 -I - "${1:-check}" <<'P'
import json,sys,time,urllib.request
def rpc(m,p=[]):
    r=urllib.request.Request('http://127.0.0.1:9601',data=json.dumps({'jsonrpc':'2.0','id':1,'method':'paranoid_'+m,'params':p}).encode(),headers={'Content-Type':'application/json'})
    d=json.load(urllib.request.urlopen(r,timeout=90)); return d.get('result'),(d.get('error') or {}).get('message')
c=json.load(open('card.json')); tip,_=rpc('blockCount'); found,_=rpc('getObjectInstances',[c['opening_hex'],0,8]); coins=found['slots']
if not coins: sys.exit('No coin on the card right now (block %d).'%tip)
s=max(coins,key=lambda x:int(x.get('amount_micronoid') or x.get('amount') or 0)); print('Block',tip,'| the card opens at block',c['ends'],'| coin:',s)
req={'opening_hex':c['opening_hex'],'slot_index':s['slot_index'],'creation_id':s['creation_id'],'terminal':True,'payout':None,'fee_micronoid':0,'expected_recovery':True}
pre,err=rpc('previewObjectCall',[req])
if err: sys.exit('Not possible yet: '+err)
print('Ready. Fee',pre['fee_micronoid']/1e6,'NOID, goes to',(pre.get('payout') or {}).get('address') or c['home'])
if sys.argv[1]!='send': sys.exit('Checked only. Nothing was sent.')
done,err=rpc('walletCallObject',[req])
if err: sys.exit('Refused: '+err)
print('Sent. It lands in your wallet with the next block:',json.dumps(done)[:300])
P
