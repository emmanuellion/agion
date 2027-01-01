"""Relais entre les conteneurs des tâches et le service du modèle.

Il garde la clé, refuse ce qui ne vient pas d'un réseau privé, impose le modèle et
l'effort, arrête tout au budget, et écrit une ligne par appel dans METER_LOG.
"""
import asyncio
import ipaddress
import json
import os
import pathlib
import time

from aiohttp import ClientError, ClientSession, ClientTimeout, web

UPSTREAM = os.environ.get("UPSTREAM", "https://api.commandcode.ai/provider/v1").rstrip("/")
MODEL = os.environ.get("MODEL", "deepseek/deepseek-v4.1-flash")
EFFORT = os.environ.get("EFFORT", "high")
EFFORTS = ["none", "minimal", "low", "medium", "high", "xhigh", "max"]
KEY = pathlib.Path(os.environ["KEY_FILE"]).read_text().strip()
TOKEN = os.environ["METER_TOKEN"]
LOG = pathlib.Path(os.environ["METER_LOG"])
BUDGET = float(os.environ.get("BUDGET", "25"))
# $ par million de tokens (lus, en cache, écrits), si le service ne donne pas le coût : le tarif double de
# CommandCode vu dans evals/results/2026-12-23-quatre-agents, pour arrêter trop tôt plutôt que trop tard.
PRICES = [float(price) for price in os.environ.get("PRICES", "0.30 0.006 1.20").split()]
spent = sum(json.loads(line).get("cost") or 0 for line in LOG.read_text().splitlines()) if LOG.exists() else 0.0


def counted(usage):
    read, wrote = usage.get("prompt_tokens") or 0, usage.get("completion_tokens") or 0
    cached = (usage.get("prompt_tokens_details") or {}).get("cached_tokens") or 0
    cost = usage.get("estimated_cost")
    if cost is None:
        cost = ((read - cached) * PRICES[0] + cached * PRICES[1] + wrote * PRICES[2]) / 1e6
    return {"in": read, "cached": cached, "out": wrote, "thought": (usage.get("completion_tokens_details") or {}).get("reasoning_tokens"), "cost": cost}


def note(row):
    with LOG.open("a") as file:
        file.write(json.dumps(row) + "\n")


async def relay(request):
    global spent
    if not ipaddress.ip_address(request.remote).is_private or request.match_info["token"] != TOKEN:
        return web.Response(status=403)
    if spent >= BUDGET:
        note({"ts": time.time(), "trial": request.match_info["trial"], "status": 402, "error": "budget"})
        return web.json_response({"error": {"message": f"budget du banc atteint : {spent:.2f} $"}}, status=402)
    body = await request.json()
    row = {"ts": time.time(), "trial": request.match_info["trial"], "messages": len(body.get("messages", [])), "effort_asked": body.get("reasoning_effort")}
    # L'agent peut demander moins (résumé, relance après une réflexion en boucle), jamais plus.
    asked = body.get("reasoning_effort")
    calmer = asked in EFFORTS and EFFORTS.index(asked) < EFFORTS.index(EFFORT)
    body.update(model=MODEL, reasoning_effort=asked if calmer else EFFORT)
    if body.get("stream"):
        body["stream_options"] = {"include_usage": True}
    started, tail, out = time.monotonic(), b"", None
    try:
        async with request.app["session"].post(f"{UPSTREAM}/chat/completions", json=body, headers={"Authorization": f"Bearer {KEY}", "CommandCode-Session-Id": row["trial"]}) as answer:
            row["status"] = answer.status
            out = web.StreamResponse(status=answer.status, headers={"Content-Type": answer.headers.get("Content-Type", "application/json")})
            await out.prepare(request)
            async for chunk in answer.content.iter_any():
                row.setdefault("first_s", round(time.monotonic() - started, 2))
                tail += chunk
                await out.write(chunk)
            await out.write_eof()
            return out
    except ConnectionResetError as error:
        if out is None:  # Le service, avant de répondre.
            row["error"] = f"{type(error).__name__}: {error}"[:300]
            raise
        row["left"] = True  # L'agent a raccroché : à la fin de la réponse, ou tué au bout du temps.
        return out
    except (ClientError, asyncio.TimeoutError) as error:
        row["error"] = f"{type(error).__name__}: {error}"[:300]
        raise
    finally:
        row["seconds"] = round(time.monotonic() - started, 2)
        text = tail.decode("utf-8", "replace")
        for line in text.splitlines() if body.get("stream") else [text]:
            try:
                piece = json.loads(line.removeprefix("data:").strip())
            except ValueError:
                continue
            for choice in piece.get("choices") or []:
                row["finish"] = choice.get("finish_reason") or row.get("finish")
            if piece.get("usage"):
                row.update(counted(piece["usage"]))
        if row.get("status", 0) >= 400:
            row["error"] = text[:500]
        spent += row.get("cost") or 0
        note(row)


async def main():
    app = web.Application(client_max_size=256 * 1024 * 1024)
    app["session"] = ClientSession(timeout=ClientTimeout(total=None, connect=30, sock_read=600))
    app.router.add_post("/{token}/{trial}/v1/chat/completions", relay)
    runner = web.AppRunner(app, access_log=None)
    await runner.setup()
    await web.TCPSite(runner, "0.0.0.0", int(os.environ.get("METER_PORT", "18788"))).start()
    await asyncio.Event().wait()


asyncio.run(main())
