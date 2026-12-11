#!/usr/bin/env python3
"""Minimal loopback llama.cpp server for the chat command contract."""
import json
import os
import socketserver
import sys
from http.server import BaseHTTPRequestHandler


class Model(BaseHTTPRequestHandler):
    # Pelo socket Unix não há endereço do cliente para registrar.
    def log_message(self, *args):
        pass

    def address_string(self):
        return "socket"

    def reply(self, content_type, body):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.end_headers()
        self.wfile.write(body.encode())

    def do_GET(self):
        if self.path == "/health":
            self.reply("application/json", "{}")
        else:
            self.send_error(404)

    def do_POST(self):
        if self.path != "/v1/chat/completions":
            return self.send_error(404)
        if self.headers.get("Authorization") != "Bearer " + os.environ["LLAMA_API_KEY"]:
            return self.send_error(401)
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if not request.get("stream"):
            asked = " ".join(str(m.get("content", "")) for m in request["messages"] if m["role"] == "user")
            intent = {"intencao": "lembrete" if "me lembra" in asked else "conversa", "privacidade": "publico",
                      "consultar": False, "palavras_chave": []}
            message = {"content": json.dumps(intent)}
            return self.reply("application/json", json.dumps({"choices": [{"message": message}]}))

        messages = request["messages"]
        previous = [m["content"] for m in messages if m["role"] == "assistant"]
        chunks = [previous[-1] if previous else "Primeira", " resposta."]
        events = ["data: " + json.dumps({"choices": [{"delta": {"content": part}}]})
                  for part in chunks]
        if messages[-1]["content"] != "Interrompa o fluxo":
            events.append("data: [DONE]")
        self.reply("text/event-stream", "\n\n".join(events) + "\n\n")


class Server(socketserver.UnixStreamServer):
    pass


Server(sys.argv[sys.argv.index("--host") + 1], Model).serve_forever()
