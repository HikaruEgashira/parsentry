"""Example Notes API (Flask)."""
from flask import Flask, request, jsonify, g
import requests

app = Flask(__name__)


@app.before_request
def log_access():
    g.db.execute("INSERT INTO access_logs (ip, path, at) VALUES (?, ?, datetime('now'))",
                 (request.remote_addr, request.path))


@app.post("/signup")
def signup():
    body = request.json
    g.db.execute("INSERT INTO users (email, display_name, birthdate) VALUES (?, ?, ?)",
                 (body["email"], body["name"], body.get("birthdate")))
    # Marketing analytics
    requests.post("https://analytics.example.com/track", json={"email": body["email"]})
    return jsonify(ok=True)


@app.get("/users/<int:user_id>")
def get_user(user_id):
    # No authentication: any caller can read any profile.
    row = g.db.execute("SELECT id, email, display_name, birthdate FROM users WHERE id = ?", (user_id,)).fetchone()
    return jsonify(dict(row))


@app.delete("/users/<int:user_id>")
def delete_user(user_id):
    if g.user_id != user_id:
        return jsonify(error="forbidden"), 403
    g.db.execute("UPDATE users SET deleted_at = datetime('now') WHERE id = ?", (user_id,))
    return jsonify(ok=True)


@app.get("/notes")
def list_notes():
    rows = g.db.execute("SELECT id, body FROM notes WHERE user_id = ?", (g.user_id,)).fetchall()
    return jsonify([dict(r) for r in rows])
