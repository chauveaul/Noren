# A fake makiwm for the NORE-426 visual diff: the reference bar's state (workspaces 1 and 2,
# a focused "zsh" window on 1).
import json, os, socket, sys, threading
path = sys.argv[1]
out = {"name": "Built-in Retina Display", "model": "Built-in Retina Display",
       "logical": {"x": 0, "y": 0, "width": 1800, "height": 1169, "scale": 2.0, "transform": "Normal"}}
ws = [{"id": 1, "idx": 1, "name": None, "output": out["name"], "is_urgent": False, "is_active": True,
       "is_focused": True, "active_window_id": 10},
      {"id": 2, "idx": 2, "name": None, "output": out["name"], "is_urgent": False, "is_active": False,
       "is_focused": False, "active_window_id": 11}]
wins = [{"id": 10, "title": "zsh", "app_id": "kitty", "workspace_id": 1, "is_focused": True,
         "is_floating": False, "is_urgent": False, "layout": {"pos_in_scrolling_layout": [1, 1]}},
        {"id": 11, "title": "x", "app_id": "kitty", "workspace_id": 2, "is_focused": False,
         "is_floating": False, "is_urgent": False, "layout": {"pos_in_scrolling_layout": [1, 1]}}]
def serve(c):
    f = c.makefile("rw")
    for line in f:
        req = json.loads(line)
        if req == "EventStream":
            f.write(json.dumps({"Ok": "Handled"}) + "\n")
            for ev in ({"WorkspacesChanged": {"workspaces": ws}}, {"WindowsChanged": {"windows": wins}}):
                f.write(json.dumps(ev) + "\n")
            f.flush()
            threading.Event().wait()
        elif req == "Outputs":
            f.write(json.dumps({"Ok": {"Outputs": {out["name"]: out}}}) + "\n")
        else:
            f.write(json.dumps({"Err": "fake"}) + "\n")
        f.flush()
if os.path.exists(path): os.remove(path)
s = socket.socket(socket.AF_UNIX); s.bind(path); s.listen()
while True:
    c, _ = s.accept(); threading.Thread(target=serve, args=(c,), daemon=True).start()
