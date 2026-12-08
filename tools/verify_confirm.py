#!/usr/bin/env python3
"""Проверка 11 CONFIRM-целей deep-actions на IQOO.
Метод: am start VIEW с точным URI (рендер как в CapabilityRouter) -> фокус окна ->
uiautomator dump для проверки параметров на экране -> скриншот как доказательство.
НИЧЕГО не нажимается: черновики не отправляются, звонок не совершается, импорты не подтверждаются.
"""
import json
import re
import subprocess
import time
import urllib.parse
from pathlib import Path

ADB = ['/home/netgt/Документы/deepseek-harness/agent-os/tc/sdk/platform-tools/adb', '-s', '10AEBR247X001QD']
ROOT = Path(__file__).resolve().parents[1]
SHOTS = ROOT / 'docs' / 'verify-confirm'
OUT = ROOT / 'docs' / 'CONFIRM-VERIFY-RESULTS.tsv'

ADGUARD_STAMP = 'sdns://AQMAAAAAAAAAETk0LjE0MC4xNC4xNDo1NDQzINErR_JS3PLCu_iZEIbq95zkSV2LFsigxDIuUso_OQhzIjIuZG5zY3J5cHQuZGVmYXVsdC5uczEuYWRndWFyZC5jb20'
MESH_CHANNEL = '1UYxT1VKMFdRS0pIM1NLQjQ0R0VBS0dTRUlZRktZQ0hQ'  # дефолтный LongFast из доков Meshtastic

# id, capability, package, uriTemplate, params, ожидаемые подстроки на экране
CASES = [
    ('telegram.draft@org.telegram.messenger', 'telegram.draft', 'org.telegram.messenger',
     'tg://resolve?domain={username}&text={text}',
     {'username': 'telegram', 'text': 'Walter test draft'},
     ['org.telegram.messenger', 'Walter test draft']),
    ('mail.compose@com.google.android.gm', 'mail.compose', 'com.google.android.gm',
     'mailto:{to}?subject={subject}&body={body}',
     {'to': 'test@example.com', 'subject': 'Walter test', 'body': 'Draft body line'},
     ['test@example.com']),
    ('mail.compose@ru.yandex.mail', 'mail.compose', 'ru.yandex.mail',
     'mailto:{to}?subject={subject}&body={body}',
     {'to': 'test@example.com', 'subject': 'Walter test', 'body': 'Draft body line'},
     ['test@example.com']),
    ('sms.compose@com.android.mms', 'sms.compose', 'com.android.mms',
     'smsto:{number}?body={text}',
     {'number': '+79001234567', 'text': 'Walter test'},
     ['900', 'Walter test']),
    ('phone.dial@com.android.contacts', 'phone.dial', 'com.android.contacts',
     'tel:{number}',
     {'number': '+79001234567'},
     ['900']),
    ('taxi.order@ru.yandex.taxi', 'taxi.order', 'ru.yandex.taxi',
     'https://taxi.yandex.ru/?gfrom={from}&gto={to}',
     {'from': '55.753544,37.621202', 'to': '55.752004,37.617734'},
     ['ru.yandex.taxi']),
    ('network.openvpn_import@net.openvpn.openvpn', 'network.openvpn_import', 'net.openvpn.openvpn',
     'openvpn://import-profile/{url}',
     {'url': 'https://example.com/test.ovpn'},
     ['net.openvpn.openvpn']),
    ('network.adguard_dns@com.adguard.android.contentblocker', 'network.adguard_dns',
     'com.adguard.android.contentblocker',
     'sdns://{stamp}',
     {'stamp': ADGUARD_STAMP.replace('sdns://', '')},
     ['com.adguard.android.contentblocker']),
    ('security.otp_import@com.google.android.apps.authenticator2', 'security.otp_import',
     'com.google.android.apps.authenticator2',
     'otpauth://totp/{issuer}:{account}?secret={secret}&issuer={issuer}',
     {'issuer': 'WalterTest', 'account': 'test@example.com', 'secret': 'JBSWY3DPEHPK3PXP'},
     ['com.google.android.apps.authenticator2']),
    ('security.otp_import@ru.yandex.key', 'security.otp_import', 'ru.yandex.key',
     'otpauth://totp/{issuer}:{account}?secret={secret}&issuer={issuer}',
     {'issuer': 'WalterTest', 'account': 'test@example.com', 'secret': 'JBSWY3DPEHPK3PXP'},
     ['ru.yandex.key']),
    ('mesh.channel_import@com.geeksville.mesh', 'mesh.channel_import', 'com.geeksville.mesh',
     'https://meshtastic.org/e/#{channelSet}',
     {'channelSet': MESH_CHANNEL},
     ['com.geeksville.mesh']),
]


def sh(args, timeout=20):
    r = subprocess.run(ADB + args, capture_output=True, text=True, timeout=timeout)
    return r.stdout + r.stderr


def render(template, params):
    uri = template
    for k, v in params.items():
        uri = uri.replace('{' + k + '}', v)
    return uri


def ui_texts():
    sh(['shell', 'uiautomator', 'dump', '/sdcard/ui.xml'])
    out = sh(['shell', 'cat', '/sdcard/ui.xml'])
    m = re.search(r'<hierarchy.*?</hierarchy>', out, re.S)
    if not m:
        return []
    texts = re.findall(r'text="([^"]*)"', m.group(0))
    pkg = re.findall(r'package="([^"]+)"', m.group(0))
    return texts + pkg


def focus():
    out = sh(['shell', 'dumpsys', 'window'])
    m = re.search(r'mCurrentFocus=Window\{([^}]*)\}', out)
    return m.group(1) if m else '?'


def main():
    SHOTS.mkdir(parents=True, exist_ok=True)
    rows = ['case\tstatus\tfocus\tui_hits\tscreenshot']
    results = []
    for name, cap, pkg, tmpl, params, expected in CASES:
        uri = render(tmpl, params)
        print(f'=== {name}\nURI: {uri[:120]}', flush=True)
        # одиночные кавычки защищают & от удалённого шелла adb
        launch = sh(['shell', 'am', 'start', '-a', 'android.intent.action.VIEW',
                     '-d', "'" + uri + "'", '-p', pkg])
        time.sleep(4)
        f = focus()
        texts = ui_texts()
        hits = [e for e in expected if any(e.lower() in t.lower() for t in texts if t)]
        shot = SHOTS / f'{name.replace("@", "_").replace(".", "_")}.png'
        with open(shot, 'wb') as fp:
            fp.write(subprocess.run(ADB + ['exec-out', 'screencap', '-p'],
                                    capture_output=True).stdout)
        ok_focus = pkg in f
        ok_hits = len(hits) == len(expected)
        status = 'OK' if ok_focus and ok_hits else ('FOCUS' if ok_focus else 'FAIL')
        print(f'  launch: {" / ".join(launch.strip().splitlines()[-2:])[:160]}', flush=True)
        print(f'  focus={f}', flush=True)
        shown = [t for t in texts if t.strip()][:18]
        print(f'  ui: {shown}', flush=True)
        print(f'  hits={hits}/{expected} status={status}', flush=True)
        rows.append(f'{name}\t{status}\t{f}\t{";".join(hits)}\t{shot.name}')
        results.append((name, status, uri))
        sh(['shell', 'input', 'keyevent', 'KEYCODE_HOME'])
        time.sleep(2)
    OUT.write_text('\n'.join(rows) + '\n', encoding='utf-8')
    print('\nИТОГ:', flush=True)
    for name, status, uri in results:
        print(f'  {status:5s} {name}  {uri[:90]}', flush=True)
    print(f'WROTE {OUT}', flush=True)


if __name__ == '__main__':
    main()
