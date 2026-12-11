#!/usr/bin/env python3
"""Send a Walter TaskEnvelope through Mail.ru without exposing app passwords."""
import argparse
import json
import smtplib
import time
import imaplib
from email.message import EmailMessage
from pathlib import Path


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--config", default=str(Path.home() / ".config/walter/mail-remote.json"))
    parser.add_argument("--from", dest="source", choices=["phone", "desktop"], default="phone")
    parser.add_argument("--to", dest="target", choices=["phone", "desktop"], default="desktop")
    parser.add_argument("--query", required=True)
    parser.add_argument("--task-id", required=True)
    parser.add_argument("--source-device", default=None)
    parser.add_argument("--target-device", default=None)
    parser.add_argument("--wait", action="store_true")
    args = parser.parse_args()

    config = json.loads(Path(args.config).read_text())
    source = config[args.source]
    target = config[args.target]
    source_device = args.source_device or ("phone-1" if args.source == "phone" else "desktop-home")
    target_device = args.target_device or ("desktop-home" if args.target == "desktop" else "phone-1")
    envelope = {
        "version": 1,
        "task_id": args.task_id,
        "idempotency_key": f"{source_device}:{args.task_id}",
        "source_device": source_device,
        "target_device": target_device,
        "source_address": source["address"],
        "target_address": target["address"],
        "conversation": f"remote-{source_device}",
        "query": args.query,
        "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    message = EmailMessage()
    message["From"] = source["address"]
    message["To"] = target["address"]
    message["Subject"] = "[Walter] Remote task"
    message["X-Walter-Version"] = "1"
    message["X-Walter-Task-ID"] = args.task_id
    message["X-Walter-Idempotency-Key"] = envelope["idempotency_key"]
    message["X-Walter-Source-Device"] = source_device
    message["X-Walter-Target-Device"] = target_device
    message.set_content(json.dumps(envelope, ensure_ascii=False), subtype="plain", charset="utf-8")
    with smtplib.SMTP_SSL("smtp.mail.ru", 465, timeout=30) as smtp:
        smtp.login(source["username"], source["app_password"])
        smtp.send_message(message)
    print("TASK_SENT", args.task_id)

    if not args.wait:
        return
    deadline = time.time() + 600
    while time.time() < deadline:
        box = imaplib.IMAP4_SSL("imap.mail.ru", 993)
        box.login(source["username"], source["app_password"])
        box.select("INBOX")
        status, data = box.search(None, "SUBJECT", f'"[Walter-RESULT] {args.task_id}"')
        ids = data[0].split() if status == "OK" and data else []
        if ids:
            status, raw = box.fetch(ids[-1], "(RFC822)")
            print("RESULT_FOUND", args.task_id)
            print(raw[0][1].decode("utf-8", errors="replace"))
            box.logout()
            return
        box.logout()
        time.sleep(3)
    raise SystemExit("RESULT_TIMEOUT")


if __name__ == "__main__":
    main()
