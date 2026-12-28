"""Mène Claude Code seul comme agion-eval mène Agion : un message envoyé en cours
de route, puis une coupure suivie d'une reprise, les demandes suivantes de la même
conversation, et des réponses écrites d'avance aux demandes d'autorisation.

    python drive.py PROGRAMME prompt.md deroule.json [options de claude]

Affiche ce que Claude Code affiche. Relancé après un arrêt, il continue la même
conversation : `suite.json`, à côté du déroulé, dit où il en était.
"""
import json
import os
import pathlib
import re
import signal
import subprocess
import sys
import uuid

# La phrase qu'Agion envoie quand on relance un travail coupé (claude_code.rs, request_text).
RESUME = "Reprends ma dernière demande : continue ce qui n'est pas fini, ou réponds de nouveau si tout était fait. Ne refais pas une action déjà faite."


# Ce que l'agent d'Agion lit quand l'utilisateur refuse (calls.rs, run_tool).
REFUSED = "l'utilisateur a refusé cet appel. N'insiste pas : explique ce que tu voulais faire ou propose autre chose."


def stop(pid):
    """Tue un programme et tout ce qu'il a lancé, groupes et sessions à part compris."""
    children = {}
    for line in subprocess.run(["/bin/ps", "-axo", "pid=,ppid="], capture_output=True, text=True).stdout.splitlines():
        child, parent = map(int, line.split())
        children.setdefault(parent, []).append(child)
    family = [pid]
    for member in family:
        family += children.get(member, [])
    for member in family:
        try:
            os.kill(member, signal.SIGKILL)
        except OSError:
            pass


def main(program, prompt, script, *options):
    state = pathlib.Path(script).with_name("suite.json")
    script = json.loads(pathlib.Path(script).read_text(encoding="utf-8"))
    message, after, cut = script.get("message"), script.get("after", 0), script.get("cut", 0)
    then, refuse = script.get("then", []), script.get("refuse", [])
    request, session, calls = pathlib.Path(prompt).read_text(encoding="utf-8"), None, 0
    if state.exists():
        session, message, cut, calls, then = json.loads(state.read_text(encoding="utf-8"))
        request = RESUME
        print(json.dumps({"type": "banc_resume"}), flush=True)
    command = [program, "--print", "--verbose", "--input-format", "stream-json", "--output-format", "stream-json", "--replay-user-messages", *options]
    while True:
        claude = subprocess.Popen(command + (["--resume", session] if session else []), stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8", start_new_session=True)
        unread, waiting = set(), None  # `waiting` : le message envoyé, pas encore lu.

        def send(line):
            claude.stdin.write(json.dumps(line) + "\n")
            claude.stdin.flush()

        def say(text):
            line = str(uuid.uuid4())
            if text != "/compact":  # Une commande n'est pas relue comme un message.
                unread.add(line)
            send({"type": "user", "uuid": line, "message": {"role": "user", "content": [{"type": "text", "text": text}]}, "parent_tool_use_id": None})

        say(request)
        stopped = False
        for line in claude.stdout:
            print(line, end="", flush=True)
            try:
                event = json.loads(line)
            except ValueError:
                continue
            asked = event.get("request") or {}
            if event.get("type") == "control_request" and asked.get("subtype") == "can_use_tool":
                call = f"{asked['tool_name']} {json.dumps(asked['input'], ensure_ascii=False)}"
                no = any(re.search(pattern, call) for pattern in refuse)
                print(json.dumps({"type": "banc_refused" if no else "banc_allowed", "call": call}, ensure_ascii=False), flush=True)
                send({"type": "control_response", "response": {"subtype": "success", "request_id": event["request_id"],
                      "response": {"behavior": "deny", "message": REFUSED} if no else {"behavior": "allow", "updatedInput": asked["input"]}}})
                continue
            session = event.get("session_id") or session
            if event.get("isReplay"):
                unread.discard(event.get("uuid"))
                waiting = waiting if unread else None
            elif event.get("type") == "user" and not event.get("parent_tool_use_id"):
                content = event["message"].get("content")
                calls += sum(block.get("type") == "tool_result" for block in content if isinstance(block, dict)) if isinstance(content, list) else 0
            elif event.get("type") == "result" and not unread and not message:
                if not then:
                    break
                message, after = then.pop(0), 0
            if session and event.get("type") in ("assistant", "user"):  # Avant, il n'y a rien à reprendre.
                part = state.with_suffix(".part")
                part.write_text(json.dumps([session, waiting or message, cut, calls, then]), encoding="utf-8")
                part.replace(state)
            ended = event.get("type") == "result" and not unread
            if message and (calls >= after or ended):
                say(message)
                waiting, message = message, None
            elif cut and calls >= cut and not message and not unread:
                stopped, cut = True, 0
                # Pas `stop` : un agent enfermé ne peut pas lancer ps.
                claude.terminate()  # Il arrête ses commandes en partant.
                try:
                    claude.wait(5)
                except subprocess.TimeoutExpired:
                    os.killpg(claude.pid, signal.SIGKILL)
                break
        if not stopped:
            claude.stdin.close()
            return claude.wait()
        claude.wait()
        request = RESUME
        print(json.dumps({"type": "banc_resume"}), flush=True)


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
