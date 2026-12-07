# /// script
# requires-python = ">=3.11"
# dependencies = ["diagrams==0.24.4"]
# ///
"""Architecture diagrams for docs/architecture.md.

    nix shell nixpkgs#graphviz nixpkgs#uv -c uv run docs/architecture/render.py

Writes PNGs next to this file. White background so they read in light and dark themes.
"""

import os

from diagrams import Cluster, Diagram, Edge
from diagrams.generic.database import SQL
from diagrams.generic.network import Firewall
from diagrams.generic.storage import Storage
from diagrams.onprem.client import User
from diagrams.onprem.network import Internet
from diagrams.onprem.compute import Server as Action
from diagrams.onprem.compute import Server as Decision
from diagrams.onprem.compute import Server as StartEnd
from diagrams.generic.storage import Storage as Document
from diagrams.programming.language import Rust, TypeScript

os.chdir(os.path.dirname(os.path.abspath(__file__)))

GRAPH = {"bgcolor": "white", "pad": "0.4", "fontsize": "20", "fontname": "Helvetica", "splines": "spline", "nodesep": "0.8", "ranksep": "1.2"}
NODE = {"fontname": "Helvetica", "fontsize": "12"}
EDGE = {"fontname": "Helvetica", "fontsize": "11"}


def diagram(name: str, title: str, direction: str = "LR"):
    return Diagram(
        title, filename=name, outformat="png", show=False, direction=direction,
        graph_attr=GRAPH, node_attr=NODE, edge_attr=EDGE,
    )


def red(label: str = "") -> Edge:
    return Edge(label=label, color="firebrick", style="dashed")


# 1. Overview
with diagram("overview", "Parsentry: components"):
    person = User("person")
    with Cluster("this machine"):
        with Cluster("launchd (macOS)"):
            web = TypeScript("web (Bun)\nserver.ts\n127.0.0.1:8766")
            disc = Rust("parsentry\ndiscover --due\n(every 600 s)")
        cli = Rust("parsentry scan\n(CLI + worker)")
        with Cluster("$PARSENTRY_HOME"):
            db = SQL("parsentry.db\n(only source of truth)")
            cfg = Storage("harness.yaml\nscopes.yaml")
            wd = Storage("work directory\nper scan")
        tlc = Action("TLC\n(pinned tla2tools.jar)")
        with Cluster("srt sandbox"):
            agent = Action("agent CLI\nclaude / codex")
    person >> Edge(label="browser, loopback only") >> web
    person >> cli
    web >> Edge(label="read; SSE tails activity") >> db
    web >> Edge(label="spawn detached") >> cli
    disc >> Edge(label="candidates, ontology") >> db
    cli >> Edge(label="events, runs") >> db
    cli >> cfg
    cli >> wd
    cli >> tlc
    cli >> Edge(label="prompt") >> agent
    agent >> Edge(label="writes task output") >> wd

# 2. Scan pipeline
with diagram("pipeline", "Scan pipeline (Scan::step)"):
    inputs = Document("inputs\npaths, owner/repo,\nurl:, framework:")
    ingest = Action("ingest\ncorpus.json")
    inv = Action("inventory\n(agent)")
    model = Action("model\nthreat-model.json\n+ TLA+ (agent)")
    hand = Document("--model <dir>\nhand-written")
    verify = Action("verify\ndeterministic checks\nverify.json")
    check = Action("check\nTLC, every state")
    fix = Decision("TLC error?\nfix (agent, ≤3)")
    conf = Action("conformance\nper threat (agent)")
    report = Document("report\nfindings.sarif.json\nevaluation-log.yaml\nreport.md")
    inputs >> ingest >> inv >> model >> check
    hand >> Edge(label="validate only") >> verify >> check
    check >> fix
    fix >> Edge(label="retry") >> check
    fix >> conf >> report
    check >> Edge(label="--no-agent skips agent phases", style="dotted") >> report

# 3. Harness
with diagram("harness", "Harness pool (harness.rs)"):
    task = Action("agent task\n(model / fix /\nconformance / …)")
    with Cluster("harness.yaml profiles (priority order)"):
        p0 = Rust("profile claude\npriority 0\nmax_concurrent")
        p1 = Rust("profile codex\npriority 1\nmax_concurrent")
    health = SQL("profile_health\ncircuit breaker\n1m → 5m → 30m")
    runs = SQL("runs + activity\nmodel, tokens, cost")
    raw = Storage("runs/*.jsonl\nraw stream")
    task >> p0
    p0 >> Edge(label="failover only before\nfirst tool call", style="dashed") >> p1
    p0 >> health
    p0 >> runs
    p0 >> raw

# 4. Sandbox
with diagram("sandbox", "Agent sandbox: trust boundaries and traffic"):
    with Cluster("worker (trusted)"):
        worker = Rust("parsentry worker\nwrites srt settings,\nmatches honeytokens")
        proxy = Firewall("per-run logging proxy\nHTTP CONNECT + SOCKS5\nallowlist on host:port")
        db = SQL("parsentry.db\nguard activity\nhoneytokens table")
    with Cluster("srt boundary (untrusted agent)"):
        agent = Action("agent CLI\nTMPDIR, task dir")
        with Cluster("decoys planted in its view"):
            honey = Storage(".env, runs/ decoys,\nPARSENTRY_DEPLOY_TOKEN")
    with Cluster("filesystem"):
        rw = Storage("writable: task dir,\nTMPDIR, db, CLI state")
        ro = Storage("readable: scan inputs")
        deny = Storage("unreadable:\n~/.ssh ~/.aws ~/.config/gh\n~/.gnupg … keychain")
    with Cluster("internet"):
        api = Internet("model API\n+ url: hosts + egress:")
        other = Internet("any other host")
    worker >> Edge(label="srt --settings -- cmd") >> agent
    agent >> Edge(label="stdout stream") >> worker
    agent >> rw
    agent >> ro
    agent >> red("denied (kernel report)") >> deny
    agent >> Edge(label="loopback ports only") >> proxy
    proxy >> Edge(label="allow, bytes logged") >> api
    proxy >> red("deny") >> other
    proxy >> Edge(label="guard rows") >> db
    agent >> red("read = kill process group") >> honey

# 5. Ontology
with diagram("ontology", "Discovery and ontology"):
    scopes = Storage("scopes.yaml\npath, repo, org,\nurl, host, keyword")
    disc = Rust("discover (passive)\nfs, gh metadata,\none GET per URL")
    cache = Storage("discover-cache.json\nfingerprints")
    drafts = SQL("drafts\n(candidates)")
    with Cluster("ontology (SQLite)"):
        ent = SQL("entities\ntype, source, tags, input")
        rel = SQL("relations\nhosts, owns, deploys-to,\nsame-as + evidence")
    groups = Action("groups, derived on read\nsame-as, component, tag")
    agent = Action("agent\ndiscover add | link | tag")
    person = User("person starts\nscan (active)")
    scopes >> disc >> drafts >> Edge(label="mirrored") >> ent
    disc >> cache
    agent >> ent
    agent >> rel
    ent >> groups
    rel >> groups
    groups >> person
    drafts >> person

# 6. CI and quality
with diagram("ci", "Headless CI and the quality record"):
    with Cluster("CI: parsentry scan --no-agent --model <dir>"):
        m = Document("hand-written model")
        t = Action("TLC + deterministic\nchecks, cue vet")
        exit_ = StartEnd("exit 0 / 1 (--fail-on-error)\n/ 2 (cannot run)")
        m >> t >> exit_
    with Cluster("pull request quality gate"):
        q = Action("scripts/quality.sh\nfmt, clippy, tests, bun test\non a clean checkout")
        rec = Document(".github/local-runs/quality")
        tw = Decision("Treewitness App\nverifies the record")
        q >> Edge(label="all pass") >> rec >> Edge(label="committed in PR") >> tw
