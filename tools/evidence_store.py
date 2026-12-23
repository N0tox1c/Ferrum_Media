#!/usr/bin/env python3
"""Offline evidence staging. Not a signature/provenance verifier or a release gate."""
import argparse
import hashlib
import json
import os
import re
import secrets
import stat
import sys

MAX_FILES = 32
MAX_FILE = 256 * 1024**2
MAX_TOTAL = 1024**3
BLOCK = 1024**2
ROLES = {'reference-archive','reference-signature','reference-key','snapshot','raw-log',
         'reference-lock','static-inventory','build-provenance','reconciliation-index',
         'candidate-manifest','qualification-report','frozen-denominator','candidate-matrix',
         'benchmark-report','draft-reconciliation'}

class Invalid(ValueError):
    pass

def need(ok,msg):
    if not ok: raise Invalid(msg)

class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise Invalid('invalid_arguments')

def encode(obj):
    return (json.dumps(obj,sort_keys=True,separators=(',',':'),ensure_ascii=True)+'\n').encode('ascii')

def fingerprint(st):
    return st.st_dev,st.st_ino,st.st_size,st.st_mtime_ns,st.st_ctime_ns

def stage(root, specs):
    need(os.name=='posix' and all(hasattr(os,x) for x in ('O_DIRECTORY','O_NOFOLLOW','O_NONBLOCK','geteuid')), 'unsupported_platform')
    need(0<len(specs)<=MAX_FILES,'file_count_limit')
    seen=set()
    for role,expected,_ in specs:
        need(role in ROLES and re.fullmatch('[a-f0-9]{64}',expected),'invalid_role_or_digest')
        need((role,expected) not in seen,'duplicate_entry');seen.add((role,expected))
    d=os.open(root,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
    temps=set(); entries=[]; prepared=[]; total=0
    def tempfile_in_store():
        name='.stage-'+secrets.token_hex(16)
        fd=os.open(name,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600,dir_fd=d)
        temps.add(name)
        return name,os.fdopen(fd,'wb')
    def publish(name,h,n):
        try: os.link(name,h,src_dir_fd=d,dst_dir_fd=d,follow_symlinks=False)
        except FileExistsError:
            fd=os.open(h,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK,dir_fd=d)
            with os.fdopen(fd,'rb') as current:
                before=os.fstat(fd)
                need(stat.S_ISREG(before.st_mode) and before.st_uid==os.geteuid() and not before.st_mode&0o222 and before.st_size==n,'object_conflict')
                calc=hashlib.sha256();left=n
                while left:
                    chunk=current.read(min(BLOCK,left));need(chunk,'object_conflict');calc.update(chunk);left-=len(chunk)
                need(not current.read(1) and fingerprint(os.fstat(fd))==fingerprint(before) and calc.hexdigest()==h,'object_conflict')
    try:
        st=os.fstat(d)
        need(st.st_uid==os.geteuid() and stat.S_IMODE(st.st_mode)==0o700,'store_must_be_owned_0700')
        for role,h,src in specs:
            fd=os.open(src,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK)
            with os.fdopen(fd,'rb') as stream:
                before=os.fstat(fd);n=before.st_size
                need(stat.S_ISREG(before.st_mode) and (n>0 or role=='raw-log') and 0<=n<=MAX_FILE and total+n<=MAX_TOTAL,'invalid_type_or_size')
                name,out=tempfile_in_store();calc=hashlib.sha256();left=n
                with out:
                    while left:
                        chunk=stream.read(min(left,BLOCK));need(chunk,'input_changed');calc.update(chunk);out.write(chunk);left-=len(chunk)
                    need(not stream.read(1) and fingerprint(os.fstat(fd))==fingerprint(before),'input_changed')
                    need(calc.hexdigest()==h,'input_digest_mismatch');out.flush();os.fchmod(out.fileno(),0o400);os.fsync(out.fileno())
                entries.append(dict(role=role,sha256=h,bytes=n));prepared.append((name,h,n));total+=n
        manifest=dict(kind='offline-evidence-manifest-v1',entries=sorted(entries,key=lambda e:(e['role'],e['sha256'])))
        raw=encode(manifest);mh=hashlib.sha256(raw).hexdigest();name,out=tempfile_in_store()
        with out:
            out.write(raw);out.flush();os.fchmod(out.fileno(),0o400);os.fsync(out.fileno())
        for item in prepared: publish(*item)
        os.fsync(d);publish(name,mh,len(raw));os.fsync(d)
        return {'ok':True,'manifest_sha256':mh,'manifest':manifest}
    finally:
        try:
            for name in temps: os.unlink(name,dir_fd=d)
        finally: os.close(d)

def main(argv=None):
    p=Parser(description=__doc__)
    p.add_argument('--store',required=True,help='existing private 0700 directory on a local POSIX filesystem')
    p.add_argument('--add',nargs=3,metavar=('ROLE','EXPECTED_SHA256','LOCAL_PATH'),action='append',required=True)
    try:
        a=p.parse_args(argv);result=stage(a.store,a.add);code=0
    except Invalid as error:
        result={'ok':False,'error':str(error)};code=2
    except (OSError,ValueError,NotImplementedError) as error:
        result={'ok':False,'error':'local_io_error','errno':getattr(error,'errno',None)};code=1
    sys.stdout.buffer.write(encode(result));return code

if __name__=='__main__':
    sys.exit(main())
