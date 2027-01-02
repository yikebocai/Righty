"""Exercise first-message recovery and project order with a simulated Mac.

Run with uv run --with playwright python src/mobile/tests/smoke_web.py
Requires local Chrome. All traffic is intercepted, including event streams.
"""
import base64
import json
import os
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from playwright.sync_api import sync_playwright

WEB = Path(__file__).resolve().parents[1] / "web"
GIF = base64.b64decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==")
MOCK = """
const fetchMedia = window.fetch.bind(window);
window.streams = [];
window.writes = [];
window.reads = [];
window.behavior = "stalled";
const projects = ["Alpha", "Beta", "Zeta"].map((name, order) =>
    ({id:name, name, group:name, order}));
const threads = [["old",0,100,"live"],["new",2,300,"history"],["recent",0,200,"history"]]
    .map(([id,index,updatedAt,mode])=>({id,title:id,updatedAt,mode,project:projects[index]}));
window.threadsForTest = threads;
window.fetch = async (path, options={}) => {
    if (path.includes("/image?")) return fetchMedia(path, options);
    const reply = (data, status=200) => new Response(JSON.stringify(data), {status});
    if (path === "/api/auth/me") return reply({device:{name:"tester"},csrfToken:"qa"});
    if (path === "/api/activity") {
        window.polls = (window.polls||0)+1;
        return reply({activity:window.taskMap || {}, liveThreadIds:window.sharedIds});
    }
    if (path === "/api/bots") return reply({bots:window.testBots || []});
    if (path === "/api/threads?view=projects") {
        if (window.listFailed) return reply({message:"暂时离线"},503);
        return reply({threads,projects,codexConnected:true});
    }
    if (path === "/api/threads" && options.method === "POST") {
        writes.push(JSON.parse(options.body));
        if (behavior === "offline") return reply({message:"服务未连接", committed:false},503);
        if (behavior === "reject") return reply({message:"项目未授权"},403);
        if (behavior === "drop") throw new TypeError("lost");
        if (behavior === "ok") return reply({threadId:"new"});
        return new Promise(()=>{});
    }
    if (path.startsWith("/api/creations?")) {
        reads.push(new URL(path,location.href).searchParams.get("messageId"));
        if (behavior === "unknown") return reply({status:"unknown"});
        return reply({status:"accepted",threadId:window.createdThread || "new"});
    }
    if (path.endsWith("/models")) return reply({models:[
        {id:"gpt-demo",name:"Demo",efforts:["low","high"],tiers:[{id:"fast"}]}]});
    if (path.endsWith("/continue")) {
        window.continued = JSON.parse(options.body);
        return reply({disposition:"desktop",queue:[{id:"q",clientUserMessageId:continued.clientUserMessageId,text:"Continue",revision:"rev1",editText:"Continue"}]});
    }
    if (path.includes("?window=recent")) {
        return reply({thread:threads.find(t=>t.id===path.split("/")[3].split("?")[0]),
            mode:"live",codexConnected:true,capabilities:{canSteer:true},approvals:[],
            turns:[{id:"shared",status:"inProgress",items:[]}],activeTurnId:"shared",
            queue:[{id:"q",text:"Continue",revision:"rev1",editText:"Continue"}]});
    }
    if (path.endsWith("/answers") || path.endsWith("/approvals/test/respond")) {
        const data = JSON.parse(options.body);
        (window.answers ||= []).push(data);
        if (path.endsWith("/answers")) {
            if (window.staleAsk) return reply({error:"stale_turn",message:"轮次已变化"},409);
            const replies = [{questionItemId:JSON.stringify(["request_user_input_async","ask",0]),
                question:"选择颜色",answer:data.answers[0]}];
            const text="<send_user_message_question_reply>"+JSON.stringify(replies)+"</send_user_message_question_reply>";
            return reply({disposition:"desktop",queue:[{id:"answer",text,editText:text,revision:"r"}]});
        }
        return reply({ok:true});
    }
    if (path.endsWith("/queue")) {
        const data = JSON.parse(options.body);
        (window.enqueued ||= []).push(data);
        return reply({queue:[{id:"q",clientUserMessageId:data.clientUserMessageId,text:data.text,editText:data.text,revision:"rev1"}]});
    }
    if (path.includes("/queue/")) {
        const data = options.body ? JSON.parse(options.body) : {};
        (window.actions ||= []).push({path, data, method:options.method});
        return reply({queue:path.endsWith("/edit") ?
            [{id:"q",text:data.text,editText:data.text,revision:"rev2"}] : []});
    }
    throw Error("unexpected API");
};
window.EventSource = class extends EventTarget {
    constructor(path) {
        super();
        streams.push(this);
        const thread=threads.find(t=>t.id===path.split("/")[3]);
        const data=JSON.stringify({thread,mode:window.historyMode?"history":"live",
            capabilities:{canContinue:true},codexConnected:true,approvals:[],queue:[],
            turns:[{id:"t",items:[{id:"u",type:"userMessage",text:writes.at(-1)?.text||"test"}]}]});
        setTimeout(()=>this.dispatchEvent(new MessageEvent("snapshot",{data})),100);
    }
    close() {}
};
"""


def inline_bot_mentions(browser):
    page = browser.new_page(viewport={"width": 375, "height": 780}, is_mobile=True, has_touch=True)
    bots = [{"id": name.lower(), "displayName": name, "pluginUri": f"plugin://{name.lower()}@righty",
             "enabled": True} for name in ("Coder", "Reviewer")]
    page.add_init_script("window.testBots = " + json.dumps(bots) + ";\n" + MOCK)

    def local(route):
        name = urlparse(route.request.url).path.lstrip("/") or "index.html"
        if name not in {file.name for file in WEB.iterdir()}:
            return route.abort()
        route.fulfill(path=WEB / name)

    page.route("**/*", local)
    page.set_default_timeout(5000)
    page.goto("https://righty.test/")
    composer = page.locator("#composer-input")

    def new_thread():
        page.click("#btn-new-thread")
        page.locator(".project-choice").first.click()
        composer.wait_for()

    def pick(name, trigger="@"):
        page.keyboard.insert_text(trigger)
        page.locator(f'[data-bot-id="{name.lower()}"]').tap()
        assert composer.evaluate("el => el === document.activeElement")
        assert "@" + name in composer.input_value()

    new_thread()
    composer.fill("👋先写，之后复核。")
    composer.evaluate("el => el.setSelectionRange(3, 3)")
    pick("Coder")
    page.keyboard.insert_text("帮我")
    composer.evaluate("el => {const i = el.value.indexOf('复核'); el.setSelectionRange(i, i)}")
    pick("Reviewer", "＠")
    page.keyboard.insert_text("帮我")
    tokens = page.locator(".composer .bot-token")
    assert tokens.all_text_contents() == ["@Coder", "@Reviewer"]
    assert tokens.first.evaluate("el => getComputedStyle(el).backgroundColor") != "rgba(0, 0, 0, 0)"
    text = composer.input_value()
    assert text.replace(" ", "") == "👋先@Coder帮我写，之后@Reviewer帮我复核。"
    page.click("#btn-back-threads")
    new_thread()
    assert composer.input_value() == text
    assert tokens.all_text_contents() == ["@Coder", "@Reviewer"]
    page.evaluate("window.behavior = 'reject'")
    page.click("#send")
    page.wait_for_selector("#send:enabled")
    assert composer.input_value() == text
    composer.evaluate("""el => {
        el.focus();
        const i = el.value.indexOf('@Coder');
        el.setSelectionRange(i, i + 6);
    }""")
    page.keyboard.press("Backspace")
    assert tokens.all_text_contents() == ["@Reviewer"]
    page.click("#send")
    page.wait_for_function("writes.length === 2")
    one, two = page.evaluate("writes")
    assert one["botIds"] == ["coder", "reviewer"]
    assert one["text"] == text.replace("@Coder", "[@Coder](plugin://coder@righty)").replace(
        "@Reviewer", "[@Reviewer](plugin://reviewer@righty)")
    assert two["botIds"] == ["reviewer"] and "coder" not in two["text"].lower()

    # Typing @ directly before an existing mention (@@Reviewer) preserves both mentions,
    # and inserting a whole email address does not trigger the picker.
    page.click("#btn-back-threads")
    new_thread()
    composer.fill("请看。")
    composer.evaluate("el => el.setSelectionRange(2, 2)")
    pick("Reviewer")
    composer.evaluate("el => {const i = el.value.indexOf('@Reviewer'); el.setSelectionRange(i, i)}")
    page.keyboard.insert_text("@")
    page.locator('[data-bot-id="coder"]').tap()
    both = composer.input_value()
    assert both.startswith("请看@Coder @Reviewer") and both.endswith("。"), both
    composer.evaluate("el => el.setSelectionRange(el.value.length, el.value.length)")
    page.keyboard.insert_text("user@example.org")
    assert page.locator("#sheet-bots").is_hidden()
    composer.fill("firstthen")
    composer.evaluate("el => el.setSelectionRange(5, 5)")
    pick("Coder")
    assert composer.input_value() == "first@Coder then"
    # Plain @names stay plain. Changing a selected token revokes its highlight.
    composer.evaluate("el => el.setSelectionRange(9, 9)")
    page.keyboard.insert_text("x")
    assert tokens.count() == 0
    composer.fill("@Coder " + "中文 mixed 👋 " * 50)
    composer.evaluate("el => el.setSelectionRange(el.value.length, el.value.length)")
    pick("Reviewer")
    assert tokens.all_text_contents() == ["@Reviewer"]
    composer.evaluate("el => el.scrollTop = el.scrollHeight")
    page.wait_for_function("""() => {
        const input = document.querySelector("#composer-input");
        const layer = input.previousElementSibling;
        return input.scrollTop > 0 && layer.scrollTop === input.scrollTop &&
            input.scrollHeight === layer.scrollHeight;
    }""")

    # Queue flow: send multi-bot message, hide steer, edit text + add/remove bot in #queue-edit.
    page.click("#btn-back-threads")
    page.evaluate("""() => {
        const baseFetch = window.fetch;
        window.queueEdits = [];
        window.fetch = async (path, options={}) => {
            if (path.endsWith("/queue") && options.method === "POST") {
                const data = JSON.parse(options.body);
                (window.enqueued ||= []).push(data);
                const text = data.text
                    .replace(/\\[@Coder\\]\\(plugin:\\/\\/coder@righty\\)/g, "@Coder")
                    .replace(/\\[@Reviewer\\]\\(plugin:\\/\\/reviewer@righty\\)/g, "@Reviewer");
                const editMentions = [
                    {id: "coder", token: "@Coder", start: text.indexOf("@Coder")},
                    {id: "reviewer", token: "@Reviewer", start: text.indexOf("@Reviewer")},
                ].filter(m => m.start >= 0);
                return new Response(JSON.stringify({
                    queue: [{
                        id: "q-bot",
                        clientUserMessageId: data.clientUserMessageId,
                        text,
                        editText: text,
                        editMentions,
                        mentions: [{name: "Coder", isRighty: true}, {name: "Reviewer", isRighty: true}],
                        revision: "rev-bot-1",
                    }]
                }));
            }
            if (path.endsWith("/queue/q-bot/edit")) {
                const data = JSON.parse(options.body);
                window.queueEdits.push(data);
                return new Response(JSON.stringify({queue: [{
                    id: "q-bot",
                    text: data.text.replace(/\\[@([^\\]]+)\\]\\(plugin:\\/\\/[^@]+@righty\\)/g, "@$1"),
                    editText: data.text,
                    editMentions: [],
                    mentions: (data.botIds || []).map(id => ({name: id, isRighty: true})),
                    revision: "rev-bot-2",
                }]}));
            }
            return baseFetch(path, options);
        };
    }""")
    page.locator(".thread-card-title").filter(has_text="old").click()
    page.wait_for_selector(".msg-row")
    page.evaluate("""() => {
        window.streams.at(-1).dispatchEvent(new MessageEvent("snapshot", {data: JSON.stringify({
            thread: {id: "old"}, mode: "live", codexConnected: true, activeTurnId: "t1",
            turns: [{id: "t1", status: "inProgress", items: [{
                type: "userMessage", id: "sent", text: "@Coder 请 [@Coder](plugin://coder@righty) 和 [@Reviewer](plugin://reviewer@righty/) 一起看",
                mentions: [{name: "Coder", botId: "coder", isRighty: true},
                           {name: "Reviewer", botId: "reviewer", isRighty: true}],
            }]}], approvals: [], queue: [],
            bots: window.testBots, capabilities: {canSteer: true, canQueue: true},
        })}));
    }""")
    page.wait_for_selector("#send:enabled")
    assert page.locator("#timeline-items .bot-token").all_text_contents() == ["@Coder", "@Reviewer"]
    assert page.locator("#timeline-items .mention-tags").count() == 0
    composer.fill("任务：完成。")
    composer.evaluate("el => el.setSelectionRange(3, 3)")
    pick("Coder")
    page.keyboard.insert_text("然后")
    pick("Reviewer")
    page.click("#send")
    page.wait_for_selector(".queue-card")
    assert page.locator(".queue-actions button").all_text_contents() == ["撤回", "编辑"]
    assert tokens.count() == 0
    assert page.locator(".queue-card .bot-token").all_text_contents() == ["@Coder", "@Reviewer"]
    queued_req = page.evaluate("window.enqueued.at(-1)")
    assert queued_req["botIds"] == ["coder", "reviewer"]
    assert queued_req["text"] == "任务：[@Coder](plugin://coder@righty) 然后@Reviewer 完成。".replace(
        "@Reviewer", "[@Reviewer](plugin://reviewer@righty)"
    )

    page.click(".queue-actions .edit-btn")
    q_input = page.locator("#queue-edit")
    assert q_input.input_value() == "任务：@Coder 然后@Reviewer 完成。"
    queued_tokens = page.locator(".menu-actions-list .bot-token")
    assert queued_tokens.all_text_contents() == ["@Coder", "@Reviewer"]
    # Remove @Reviewer and re-insert @Reviewer at the end via @ picker inside #queue-edit.
    q_input.evaluate("""el => {
        el.focus();
        const i = el.value.indexOf('@Reviewer');
        el.setSelectionRange(i, i + 9);
    }""")
    page.keyboard.press("Backspace")
    assert queued_tokens.all_text_contents() == ["@Coder"]
    q_input.evaluate("el => el.setSelectionRange(el.value.length, el.value.length)")
    page.keyboard.insert_text(" ")
    page.keyboard.insert_text("@")
    page.locator('[data-bot-id="reviewer"]').tap()
    assert page.locator("#sheet-menu").is_visible()
    assert q_input.evaluate("el => el === document.activeElement")
    assert queued_tokens.all_text_contents() == ["@Coder", "@Reviewer"]
    page.click("#queue-save")
    page.wait_for_selector("#queue-save", state="hidden")
    edited_req = page.evaluate("window.queueEdits.at(-1)")
    assert edited_req["botIds"] == ["coder", "reviewer"]
    assert edited_req["text"] == "任务：[@Coder](plugin://coder@righty) 然后 完成。 [@Reviewer](plugin://reviewer@righty)"
    page.close()


def run(browser):
    inline_bot_mentions(browser)
    page = browser.new_page(viewport={"width": 375, "height": 780}, is_mobile=True, has_touch=True)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))

    media = []

    def local(route):
        name = urlparse(route.request.url).path.lstrip("/") or "index.html"
        if name.endswith("/file") and "render=html" in route.request.url:
            return route.fulfill(content_type="text/html", body="<h1>静态网页</h1>")
        if name.endswith("/image"):
            query = parse_qs(urlparse(route.request.url).query)
            media.append((query["turn"][0], query["item"][0], query["kind"][0]))
            if query["item"] == ["expired"]:
                return route.fulfill(status=404)
            return route.fulfill(body=GIF, content_type="image/gif")
        if name not in {file.name for file in WEB.iterdir()}:
            return route.abort()
        route.fulfill(path=WEB / name)

    page.route("**/*", local)
    page.add_init_script(MOCK)
    page.set_default_timeout(6000)
    page.goto("https://righty.test/")
    page.wait_for_selector(".project-title")
    assert page.locator(".project-title").all_text_contents() == ["Zeta", "Alpha"]
    assert page.locator(".thread-card-title").all_text_contents() == ["new", "recent", "old"]
    assert page.locator("#btn-refresh-threads").count() == 0
    assert page.locator("#view-threads .topbar-right button").count() == 1
    def preferences(language, theme):
        page.click("#btn-list-menu")
        page.click("#menu-prefs")
        page.select_option("#language", language)
        page.select_option("#theme", theme)
        page.click("#prefs-save")

    preferences("en", "dark")
    page.reload()
    page.wait_for_selector('html[lang="en"][data-theme="dark"] .project-title')
    assert "Search" in page.get_attribute("#thread-filter", "placeholder")
    preferences("en", "system")
    for theme in ("light", "dark", "light"):
        page.emulate_media(color_scheme=theme)
        page.wait_for_selector(f'html[data-theme="{theme}"]')
    page.evaluate("window.historyMode=true")
    page.locator(".thread-card-title").first.click()
    page.wait_for_selector("#model-picker:enabled")
    assert not page.is_visible("#thread-mode-pill")
    page.evaluate("""() => {
        const data = JSON.stringify({activity:{stage:"command",startedAt:1000},serverTime:1062});
        streams.at(-1).dispatchEvent(new MessageEvent("desktop_activity",{data}));
    }""")
    assert page.inner_text("#activity-label") == "Running on desktop"
    assert page.inner_text("#activity-time").startswith("1:0")
    page.evaluate("window.dispatchEvent(new Event('righty-network-changed'))")
    page.wait_for_selector("#activity", state="hidden")
    page.clock.run_for(200)
    for index, name in enumerate(["camera", "gallery", "file"]):
        page.click("#attach")
        choices = page.locator(".attachment-choice")
        assert choices.all_text_contents() == ["Take photo", "Photo library", "Files"]
        with page.expect_file_chooser() as picker:
            choices.nth(index).click()
        field = picker.value.element
        assert field.get_attribute("id") == name + "-input"
        assert field.get_attribute("capture") == ("environment" if index == 0 else None)
        assert picker.value.is_multiple() == (index != 0)
        picker.value.set_files([])
    page.click("#model-picker")
    page.select_option("#effort-choice", "high")
    page.select_option("#tier-choice", "fast")
    page.click("#save-model")
    assert "⚡" in page.inner_text("#model-label")
    assert not page.evaluate("!!window.continued")
    page.fill("#composer-input", "Continue")
    page.click("#send")
    page.wait_for_function("!!window.continued")
    assert page.evaluate("continued.settings") == {"model":"gpt-demo","effort":"high","serviceTier":"fast"}
    page.wait_for_selector(".queue-card")
    assert page.locator(".queue-actions button").all_text_contents() == ["Withdraw", "Edit"]
    assert page.inner_text("#queue-label") == "Waiting for Mac"
    assert "Queued" not in page.inner_text("#toast")
    page.clock.fast_forward(6100)
    page.wait_for_selector(".queue-actions .steer-btn")
    assert page.inner_text(".queue-actions .steer-btn") == "Steer"
    assert page.inner_text("#thread-mode-pill") == "Shared · Running"
    assert page.inner_text("#queue-label") == "Queued"
    page.click("#btn-back-threads")
    preferences("zh", "light")
    page.reload()
    page.wait_for_selector('html[lang="zh-CN"][data-theme="light"] .project-title')
    page.evaluate("window.listFailed=true; window.dispatchEvent(new Event('online'))")
    page.wait_for_selector("#retry-list")
    page.evaluate("window.listFailed=false")
    page.click("#retry-list")
    page.wait_for_selector("#retry-list", state="hidden")
    page.click("#btn-list-menu img")
    assert page.inner_text("#sheet-menu-title") == "设备与会话"
    assert page.is_visible("#menu-logout")
    page.click("#btn-close-menu")
    page.click("#btn-new-thread")
    assert page.locator(".project-choice span").all_text_contents() == ["Zeta", "Alpha", "Beta"]
    page.locator(".project-choice").first.click()

    def send(behavior):
        page.evaluate("mode => window.behavior = mode", behavior)
        page.fill("#composer-input", "请检查表格")
        page.click("#send")

    send("reject")
    page.wait_for_selector("#send:enabled")
    assert page.input_value("#composer-input") == "请检查表格"
    assert page.is_hidden("#first-message")
    send("stalled")
    assert page.inner_text("#first-message") == "请检查表格"
    assert page.input_value("#composer-input") == ""
    assert page.inner_text("#upload-status")
    assert page.is_editable("#composer-input")
    page.fill("#composer-input", "首条消息之后的草稿")
    page.wait_for_selector("#timeline-items .msg-row")
    assert page.input_value("#composer-input") == "首条消息之后的草稿"
    page.fill("#composer-input", "")
    assert page.evaluate("writes.length===2 && reads.length===1 && reads[0]===writes[1].clientUserMessageId")
    assert page.locator(".msg-row.user:visible").count() == 1

    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    send("drop")
    page.wait_for_selector("#timeline-items .msg-row")
    assert page.evaluate("writes.length===3 && reads.at(-1)===writes.at(-1).clientUserMessageId")
    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    page.clock.install()
    send("unknown")
    page.clock.fast_forward(26000)
    page.wait_for_selector('#send[data-mode="check"]:enabled')
    assert page.input_value("#composer-input") == "请检查表格"
    page.evaluate("behavior='ok'")
    page.click("#send")
    page.wait_for_selector("#timeline-items .msg-row")
    assert page.evaluate("writes.length===4 && reads.at(-1)===writes.at(-1).clientUserMessageId")
    page.evaluate("""() => {
        const data = JSON.stringify({turnId:"t",itemId:"x",delta:"old stream"});
        streams[0].dispatchEvent(new MessageEvent("agent_delta",{data}));
        streams[0].dispatchEvent(new MessageEvent("auth_revoked"));
    }""")
    page.wait_for_timeout(100)
    assert page.is_visible("#view-thread")
    assert "old stream" not in page.inner_text("#timeline-items")
    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    send("offline")
    page.wait_for_selector("#send:enabled")
    assert page.input_value("#composer-input") == "请检查表格"
    assert page.inner_text("#toast") == "服务未连接"
    send("unknown")
    page.clock.fast_forward(26000)
    page.wait_for_selector("#resume-draft")
    assert not page.is_editable("#composer-input")
    page.click("#resume-draft")
    assert page.is_editable("#composer-input")
    page.evaluate("behavior='ok'")
    page.click("#send")
    page.wait_for_selector("#timeline-items .msg-row")
    assert page.evaluate("writes.length===7 && writes[5].clientUserMessageId===writes[6].clientUserMessageId")
    page.click("#btn-thread-menu img")
    assert page.is_visible("#menu-refresh")
    page.click("#btn-close-menu")
    page.evaluate("""() => {
        window.emit = (name, payload) => streams.at(-1).dispatchEvent(new MessageEvent(name,
            {data:JSON.stringify({turnId:"t", ...payload})}));
        emit("item_completed",{item:{type:"mcpToolCall",id:"call",server:"cua_repl",tool:"js",
            status:"failed",failureLabel:"电脑控制连接失败",error:"连接失败"}});
        emit("agent_delta",{itemId:"b",delta:"::browser-comp"});
    }""")
    page.clock.run_for(50)
    assert "::browser" not in page.inner_text("#timeline-items")
    page.evaluate("""() => emit("agent_delta",{itemId:"b",delta:'lete{title="Confirmed browser access unavailable"}'})""")
    page.clock.run_for(50)
    assert "浏览器不可用" in page.inner_text("#timeline-items")
    assert "电脑控制连接失败" in page.inner_text("#timeline-items")
    assert page.locator(".assistant .copy").count() == 0
    page.evaluate(r"""() => {
        emit("item_completed",{item:{type:"agentMessage",id:"b",text:"浏览器操作结束",browserActivity:"<img src=x>"}});
        emit("item_completed",{item:{type:"agentMessage",id:"code",text:'~~~\n::browser-complete{title="示例"}\n~~~'}});
    }""")
    assert page.locator(".turn-note img").count() == 0
    assert "::browser-complete" in page.inner_text("#timeline-items pre")
    assert page.locator(".code-head button.copy").count() == 1
    page.evaluate("""() => emit("agent_delta",{itemId:"answer",delta:"可以长按选择这段文字"})""")
    page.clock.run_for(50)
    assert page.locator(".msg-row > button.copy").count() == 0
    message = page.locator(".assistant .msg-bubble").last
    message.select_text()
    assert page.evaluate("getSelection().toString().trim()") == "可以长按选择这段文字"
    page.evaluate("""() => emit("agent_delta",{itemId:"answer",delta:"，后续内容继续接收。"})""")
    page.clock.run_for(50)
    assert page.evaluate("getSelection().toString().trim()") == "可以长按选择这段文字"
    page.evaluate("getSelection().removeAllRanges()")
    page.clock.run_for(100)
    page.wait_for_function("document.querySelector('#timeline-items').textContent.includes('后续内容继续接收')")
    assert page.locator(".msg-row > .copy").count() == 0
    page.evaluate("""() => {
        const replies = [{questionItemId:"internal", question:"是否发布？",answer:"验收后发布"},
                         {questionItemId:"private",question:"主题", answer:"<img src=x>"}];
        emit("item_completed",{item:{id:"question",type:"userMessage",
            text:"<send_user_message_question_reply>" + JSON.stringify(replies) + "</send_user_message_question_reply>"}});
        emit("thread_status",{activeTurnId:"t",statusType:"active"});
        emit("item_started",{item:{type:"commandExecution",id:"run",command:"npm test",status:"inProgress"}});
    }""")
    assert page.locator(".question-reply .answer").all_text_contents() == ["验收后发布", "<img src=x>"]
    assert "questionItemId" not in page.inner_text("#timeline-items")
    assert page.locator(".question-reply img").count() == 0
    assert page.inner_text("#activity-command") == "npm test"
    assert page.inner_text("#activity-output") == "等待输出…"
    page.clock.run_for(2200)
    assert page.inner_text("#activity-time") == "0:02"
    page.evaluate(r"""emit('command_output',{itemId:'run',outputPreview:'one\n<img src=x>'})""")
    assert page.inner_text("#activity-output") == "<img src=x>"
    assert not page.locator("#activity img").count()
    page.evaluate("""emit('item_completed',{item:{type:'commandExecution',id:'run',status:'failed',exitCode:2}})""")
    assert page.inner_text("#activity-label") == "正在处理…"
    assert "退出码 2" in page.inner_text("#timeline-items")
    page.evaluate("""() => {
        emit("item_started",{item:{type:"commandExecution",id:"next",command:"sleep 10",status:"inProgress"}});
        emit("turn_completed",{turn:{id:"t",status:"interrupted",items:[]}});
        emit("command_output",{itemId:"next",outputPreview:"stale"});
    }""")
    assert page.is_hidden("#activity")
    assert "已中断" in page.inner_text("#timeline-items")
    page.evaluate("""() => {
        window.tier = serviceTier => emit("settings_updated", {model:"gpt-6.3-astra", serviceTier});
        window.waiting = () => emit("queue_updated", {queue:[{id:"q",text:"等待修改",
            editText:"等待修改",revision:"rev1"}]});
        tier("default");
        emit("thread_status",{activeTurnId:"t",statusType:"active"});
    }""")
    assert "⚡" not in page.inner_text("#model-label")
    page.evaluate("tier('priority')")
    assert "⚡" in page.inner_text("#model-label")
    page.evaluate("tier(null)")
    assert "⚡" not in page.inner_text("#model-label")
    page.fill("#composer-input", "等待修改")
    assert page.locator("#steer, .composer .steer-btn, .queue-card").count() == 0
    assert page.get_attribute("#send", "data-mode") == "queue"
    page.click("#send")
    page.wait_for_selector(".queue-card")
    assert page.input_value("#composer-input") == ""
    assert page.evaluate('enqueued.length===1 && enqueued[0].text==="等待修改" && !window.actions')
    page.fill("#composer-input", "独立草稿")
    assert page.locator(".queue-actions button").all_text_contents() == ["撤回", "编辑", "插话"]
    page.click(".queue-actions .edit-btn")
    assert page.input_value("#queue-edit") == "等待修改"
    page.fill("#queue-edit", "修改后")
    page.click("#queue-save")
    page.wait_for_selector("#queue-save", state="hidden")
    assert page.inner_text(".queue-card-text") == "修改后"
    assert page.input_value("#composer-input") == "独立草稿"
    page.click(".queue-actions .steer-btn")
    page.wait_for_selector(".queue-card", state="detached")
    assert page.evaluate("""actions.length===2 && actions[0].path.endsWith('/queue/q/edit')
        && actions[1].path.endsWith('/queue/q/steer') && actions[1].data.expectedTurnId==='t'
        && actions[1].data.revision==='rev2'""")
    page.evaluate("waiting(); emit('thread_status', {activeTurnId:null})")
    assert page.locator(".queue-actions .steer-btn").count() == 0
    assert page.evaluate("actions.length===2")
    page.click(".queue-actions .withdraw-btn")
    page.wait_for_selector(".queue-card", state="detached")
    assert page.evaluate("actions[2].method==='DELETE'")
    page.evaluate("""() => {
        for (const item of [
            {id:"photo",type:"userMessage",imageCount:1,text:"[本地图片]"},
            {id:"view",type:"imageView",imageCount:1},
            {id:"chart",type:"agentMessage",text:"![chart](</chart 1.png>)",markdownImages:["/chart 1.png"]},
            {id:"expired",type:"userMessage",imageCount:1}
        ]) emit("item_completed",{item});
    }""")
    page.clock.resume()
    page.locator(".work").last.locator("summary").click()
    page.wait_for_selector(".photo[data-retry]")
    page.wait_for_function("""() => [...document.querySelectorAll('.turn .photo img')]
        .filter(i => i.complete && i.naturalWidth).length === 3""")
    for item in ("view", "photo", "chart"):
        assert ("t", item, "markdown" if item == "chart" else "content") in media
    assert "失效" in page.inner_text(".photo[data-retry]")
    page.locator(".photo img[alt=chart]").click()
    page.wait_for_function("document.getElementById('image-full').naturalWidth > 0")
    check_download(page, "#image-download")
    assert page.is_visible("#image-viewer")
    page.click("#image-close")
    check_questions(page)
    check_history(page)
    check_home_activity(page)
    check_shared_reconnect(page)
    check_file_viewer(page)
    check_web_preview(page)
    check_outbox(page)
    assert not errors, errors
    print("Menus, projects, outbox recovery, parallel drafts, Ask User, files, web preview, activity and automatic history passed")


def check_download(page, button, filename=None):
    page.wait_for_selector(button + ":enabled")
    if page.evaluate("navigator.userAgent.includes(' RightyAndroid/')"):
        return  # Native storage needs a WebView and an Android media provider.
    with page.expect_download() as save:
        page.click(button)
    download = save.value
    assert download.suggested_filename.endswith(".gif")
    if filename:
        assert download.suggested_filename == filename
    assert download.path().read_bytes() == GIF


def check_file_viewer(page):
    page.evaluate(r"""() => {
        const fetchOther = window.fetch;
        window.previewCalls = [];
        window.fetch = async (path, options={}) => {
            if (!path.includes("/file?")) return fetchOther(path, options);
            const q = Object.fromEntries(new URL(path,location.href).searchParams);
            previewCalls.push(q);
            const reply = data => new Response(JSON.stringify({size:2048,...data}));
            if (q.ref==="pic") return fetchOther("/api/threads/new/image?turn=t&item=pic&kind=content");
            if (q.ref==="html") return reply({kind:"markdown",text:"# 静态网页",source:"<h1>静态网页</h1>"});
            if (q.ref==="md") return reply({kind:"markdown",text:"# 版本发布计划\n\n本轮优先优化手机上的文件阅读体验。\n\n|功能|状态|\n|---|---|\n|代码行号定位|已验证|\n|表格预览|已验证|\n\n## 安装与更新\n\n- 检查安装包签名\n- 验证自动更新\n\n<script>bad()</script> ![tracking](https://example.org/image.png)"});
            if (q.ref==="code") return reply({kind:"code",text:Array.from({length:100},(_,i)=>"const n = "+i+";").join("\n")});
            if (q.ref==="sheet") return reply({kind:"table",pages:2,title:"数据"+q.page,rows:[["城市","销售额","增长率","订单数量","销售目标"],["北京","325,000","12%","1,200","45万"]]});
            if (q.ref==="pdf") return new Response(new Uint8Array([137,80,78,71]),{headers:{"Content-Type":"image/jpeg","X-Page-Count":"2"}});
            if (q.ref==="slow") return new Promise(resolve => window.lateFile=()=>resolve(reply({kind:"text",text:"stale"})));
            return new Response(JSON.stringify({message:"文件不存在或未获授权"}),{status:404});
        };
        emit("item_completed",{item:{type:"agentMessage",id:"files",text:"[版本发布计划](<文档/发布 计划.md>)、[代码](file:///project/main.py#L80)、[日志](a.log:8)、[图表](sales.xlsx)、[错误](gone.pdf)、[延迟](slow.txt)、[示例](https://example.org) [HTML](doc.html) [原图](demo.gif)",files:[
            {name:"发布 计划.md",href:"文档/发布 计划.md",ref:"md"},
            {name:"main.py",href:"file:///project/main.py#L80",ref:"code",line:80},
            {name:"a.log",href:"a.log:8",ref:"code",line:8},
            {name:"sales.xlsx",href:"sales.xlsx",ref:"sheet"},
            {name:"gone.pdf",href:"gone.pdf",ref:"gone"},
            {name:"slow.txt",href:"slow.txt",ref:"slow"},{name:"doc.html",href:"doc.html",ref:"html"},{name:"对话图片.gif",href:"demo.gif",ref:"pic"}]}});
        emit("item_completed",{item:{type:"userMessage",id:"upload",text:"参考附件\n\n📎 发布 计划.md",files:[
            {name:"发布 计划.md",ref:"md"}]}});
        emit("item_completed",{item:{type:"fileChange",status:"completed",id:"change",paths:["main.py"],files:[
            {name:"main.py",path:"main.py",ref:"code"}]}});
    }""")
    link = page.locator("#timeline-items button.file-link")
    assert link.count() == 9
    composer = page.locator("#composer-input")
    composer.fill("预览期间的草稿")
    link.first.click()
    page.wait_for_selector("#file-body table")
    assert not page.locator("#file-body script,#file-body img").count()
    assert page.evaluate("Object.keys(previewCalls[0]).sort()") == ["item","page","ref","turn"]
    page.click("#file-mode")
    assert "# 版本发布计划" in page.inner_text("#file-body pre")
    page.click("#file-close")
    page.wait_for_selector("#file-viewer",state="hidden")
    page.wait_for_function("!history.state?.filePreview")
    assert composer.input_value() == "预览期间的草稿"
    link.filter(has_text="原图").click()
    check_download(page, "#file-download", "对话图片.gif")
    assert page.is_visible("#file-viewer")
    page.click("#file-close")
    link.filter(has_text="HTML").click()
    assert not page.is_visible("#file-download")
    frame = page.frame_locator("#file-body iframe")
    frame.locator("h1").wait_for()
    assert page.locator("#file-body iframe").get_attribute("sandbox") == ""
    page.click("#file-mode")
    assert "<h1>静态网页</h1>" in page.inner_text("#file-body pre")
    assert not page.locator("#file-body h1").count()
    page.click("#file-mode")
    frame.locator("h1").wait_for()
    page.click("#file-close")
    page.wait_for_selector("#file-viewer", state="hidden")
    for label, line in (("代码","80"), ("日志","8")):
        link.filter(has_text=label).first.click()
        page.wait_for_selector(".marked-line")
        assert page.locator(".marked-line").get_attribute("data-number") == line
        assert 0 < page.locator(".marked-line").bounding_box()["y"] < 740
        if page.evaluate("navigator.userAgent.includes(' RightyAndroid/')"):
            page.evaluate("rightyBack()")
        else:
            page.go_back()
        page.wait_for_selector("#file-viewer",state="hidden")
        assert composer.input_value() == "预览期间的草稿"
    link.filter(has_text="图表").click()
    page.wait_for_selector("#file-body table")
    assert not page.evaluate("document.documentElement.scrollWidth > innerWidth")
    page.click("#file-next")
    page.wait_for_function("document.querySelector('#file-info').textContent.includes('数据2')")
    assert page.is_disabled("#file-next")
    page.click("#file-close")
    link.filter(has_text="错误").click()
    page.wait_for_selector(".file-notice button")
    assert "未获授权" in page.inner_text("#file-body")
    page.keyboard.press("Escape")
    link.filter(has_text="延迟").click()
    page.click("#file-close")
    page.locator("#timeline-items .file-card").click()
    page.evaluate("lateFile()")
    page.wait_for_selector("#file-body table")
    assert "stale" not in page.inner_text("#file-body")
    page.click("#file-close")
    page.click("#btn-thread-menu")
    page.click("#menu-files")
    page.locator("#menu-actions-list [data-file=code]").click()
    page.wait_for_selector("#file-body pre")
    page.click("#file-close")
    assert composer.input_value() == "预览期间的草稿"
    composer.fill("")


def check_web_preview(page):
    page.evaluate("""() => {
        window.webOps = [];
        const original = window.fetch;
        window.fetch = async (path, options={}) => {
            if (!path.endsWith("/web-preview")) return original(path,options);
            const q = JSON.parse(options.body);
            webOps.push(q.action);
            const reply = data => new Response(JSON.stringify(data));
            if (q.action === "list") return reply({sites:[{ref:"test",name:"node",port:5173}]});
            return reply({session:"first", path:"/app", width:q.width||390, height:q.height||700,
                tag:"a",image:q.tag?null:"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/aK0AAAAASUVORK5CYII="});
        };
        emit("item_completed",{item:{type:"agentMessage", id:"webapp",text:
            "[预览项目](http://localhost:5173/app) [外链](https://example.org/)" }});
    }""")
    page.fill("#composer-input", "测试预览")
    page.click("#timeline-items [data-site]")
    page.wait_for_selector("#web-screen")
    assert page.inner_text("#web-url") == "localhost:5173/app"
    assert not page.locator("#web-viewer iframe").count()
    page.click("#web-desktop")
    page.wait_for_selector("#web-title:has-text('1280')")
    page.click("#web-zoom")
    assert page.locator("#web-stage.web-zoomed").count()
    page.click("#web-keyboard")
    page.fill("#web-input", "测试")
    page.click("#web-send")
    page.wait_for_function("webOps.includes('text')")
    page.click("#web-refresh")
    page.wait_for_function("webOps.includes('reload')")
    page.click("#web-close")
    page.wait_for_selector("#web-viewer", state="hidden")
    assert page.input_value("#composer-input") == "测试预览"
    page.click("#btn-thread-menu")
    page.click("#menu-web")
    page.click("#web-notice button")
    page.wait_for_selector("#web-screen")
    if page.evaluate("navigator.userAgent.includes(' RightyAndroid/')"):
        page.evaluate("rightyBack()")
    else:
        page.go_back()
    page.wait_for_selector("#web-viewer", state="hidden")
    assert page.evaluate("webOps.filter(v=>v==='close').length") == 2
    assert page.input_value("#composer-input") == "测试预览"
    page.fill("#composer-input", "")


def check_outbox(page):
    # Hold every write until after the UI has painted. The real SSE echo may
    # arrive either before the HTTP response or long after it.
    page.evaluate("""() => {
        window.sent = [];
        const original = window.fetch;
        window.fetch = (path, options={}) => {
            if (options.method !== "POST") return original(path,options);
            return new Promise(resolve => {
                const data = path==="/api/attachments" ? {} : JSON.parse(options.body);
                sent.push({path, data, finish:(body,status=200) =>
                    resolve(new Response(JSON.stringify(body), {status}))});
            });
        };
        window.echo = (i, id) => emit("item_completed", {turnId:id,item:{
            type:"userMessage", id:"u"+id, clientId:sent[i].data.clientUserMessageId,
            text:sent[i].data.text}});
    }""")
    box = page.locator("#outbox .msg-bubble")
    composer = page.locator("#composer-input")

    def send(text):
        composer.fill(text)
        page.click("#send")
        assert composer.input_value() == "" and composer.is_editable()
        assert box.last.inner_text().startswith(text)

    send("第一条 <img src=x>")
    assert page.locator("#outbox img").count() == 0
    send("第二条")
    assert page.evaluate("sent.length") == 1
    composer.fill("还在写的草稿")
    assert box.count() == 2
    page.evaluate("echo(0,'live1')")
    assert box.all_inner_texts() == ["第二条"]
    page.evaluate("sent[0].finish({turn:{id:'live1'}})")
    page.wait_for_function("sent.length===2")
    assert page.evaluate("sent[1].data.text==='第二条' && sent[0].data.clientUserMessageId!==sent[1].data.clientUserMessageId")
    page.evaluate("sent[1].finish({turn:{id:'live2'}})")
    page.wait_for_selector("#outbox .msg-bubble")
    assert box.count() == 1
    page.evaluate("echo(1,'live2')")
    assert box.count() == 0 and composer.input_value() == "还在写的草稿"

    page.evaluate("emit('thread_status',{activeTurnId:'live2',statusType:'active'})")
    send("排队测试")
    page.evaluate("""() => {
        const entry = {id:"q",text:sent[2].data.text,clientUserMessageId:sent[2].data.clientUserMessageId};
        emit("queue_updated",{queue:[entry]});
        sent[2].finish({queue:[entry]});
    }""")
    page.wait_for_selector(".queue-card")
    assert box.count() == 0 and page.inner_text(".queue-card-text") == "排队测试"
    page.evaluate("emit('queue_updated',{queue:[]})")
    page.set_input_files("#file-input", {"name":"note.txt","mimeType":"text/plain","buffer":b"example"})
    send("附件测试")
    assert "note.txt" in box.inner_text() and page.is_hidden("#file-tray")
    assert page.evaluate("sent[3].path") == "/api/attachments"
    composer.fill("附件之后的草稿")
    page.evaluate("sent[3].finish({message:'上传未完成'},400)")
    page.wait_for_selector(".delivery-state.failed")
    assert composer.input_value() == "附件之后的草稿"
    composer.fill("")
    page.click(".delivery-state button")
    assert composer.input_value() == "附件测试" and "note.txt" in page.inner_text("#file-tray")
    page.click(".remove-file")

    page.evaluate("emit('thread_status',{activeTurnId:null,statusType:'idle'})")
    send("会话 A 的消息")
    composer.fill("会话 A 的下一条")
    page.click("#btn-back-threads")
    page.locator(".thread-card-title").nth(1).click()
    page.wait_for_selector(".msg-row")
    assert box.count() == 0
    send("会话 B 的消息")
    assert page.evaluate("sent[4].path!==sent[5].path")
    page.evaluate("sent[4].finish({message:'拒绝'},403);sent[5].finish({turn:{id:'b'}});echo(5,'b')")
    page.click("#btn-back-threads")
    page.locator(".thread-card-title").first.click()
    page.wait_for_selector(".delivery-state.failed")
    assert composer.input_value() == "会话 A 的下一条"
    assert box.inner_text() == "会话 A 的消息"
    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    composer.fill("先创建新会话")
    page.click("#send")
    assert page.inner_text("#first-message") == "先创建新会话"
    send("跟着第一条")
    composer.fill("创建期间的新草稿")
    assert page.evaluate("sent.length===7 && sent[6].path==='/api/threads'")
    page.evaluate("sent[6].finish({threadId:'recent'})")
    page.wait_for_function("sent.length===8")
    assert page.evaluate("sent[7].path==='/api/threads/recent/turns' && sent[7].data.text==='跟着第一条'")
    page.wait_for_selector("#timeline-items .msg-row")
    page.evaluate("sent[7].finish({turn:{id:'followup'}}); echo(7,'followup')")
    assert composer.input_value() == "创建期间的新草稿" and box.count() == 0

    # Another client's identical text is not a receipt, especially while this
    # phone is still uploading a file and has not even sent the message.
    composer.fill("")
    page.set_input_files("#file-input", {"name":"second.txt","mimeType":"text/plain","buffer":b"new"})
    send("同一段文字")
    assert page.evaluate("sent[8].path==='/api/attachments'")
    page.evaluate("""emit("item_completed", {turnId:"other",item:{
        type:"userMessage",id:"other-device",text:"同一段文字"}})""")
    assert box.count() == 1, "unrelated echo discarded a pending attachment"
    page.evaluate("sent[8].finish({message:'上传失败'},400)")
    page.click(".delivery-state.failed button")
    assert "second.txt" in page.inner_text("#file-tray")
    page.click(".remove-file")

    # Queue consumption can beat the read immediately following queue/add.
    page.evaluate("emit('thread_status',{activeTurnId:'other',statusType:'active'})")
    send("排队后立即被取走")
    page.evaluate("sent[9].finish({queuedSubmission:{id:'fast'},queue:[]})")
    page.wait_for_function("document.querySelector('#outbox .delivery-state')?.textContent.includes('同步')")
    assert box.count() == 1
    page.evaluate("echo(9,'consumed')")
    assert box.count() == 0

    # A follow-up must not execute without the instruction it depends on.
    send("第一条限制")
    send("依据限制执行")
    page.evaluate("sent[10].finish({message:'断线'},503)")
    page.wait_for_function("document.querySelectorAll('#outbox .failed').length===2")
    assert page.evaluate("sent.length===11")
    assert "暂停" in page.inner_text("#outbox")
    assert "未确认" in page.inner_text("#outbox")

    # A lookup belongs to the original creation, not the next unsent draft.
    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    page.evaluate("behavior='unknown'")
    composer.fill("首条超时")
    page.click("#send")
    composer.fill("另一条还未提交")
    page.clock.fast_forward(26000)
    page.wait_for_selector('#send[data-mode="check"]:enabled')
    assert composer.input_value() == "另一条还未提交" and box.inner_text() == "首条超时"
    page.evaluate("""() => {
        behavior="ok";
        window.createdThread="verified";
        threadsForTest.push({...threadsForTest[0],id:createdThread,updatedAt:10});
    }""")
    page.click("#send")
    page.wait_for_selector("#timeline-items .msg-row")
    assert composer.input_value() == "另一条还未提交"
    assert page.evaluate("sent.length===12 && reads.at(-1)===sent[11].data.clientUserMessageId")
    assert not box.count()

    # Two first sends in the same project can finish independently. The
    # second failed draft must be reachable after returning to the list.
    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    composer.fill("并行新建 A")
    page.click("#send")
    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    composer.fill("并行新建 B")
    page.click("#send")
    page.click("#btn-back-threads")
    page.wait_for_selector("#view-threads.active")
    page.evaluate("sent[13].finish({message:'拒绝'},403)")
    page.wait_for_function("document.querySelector('#toast').textContent.includes('保留草稿')")
    page.locator(".project-new").first.click()
    assert composer.input_value() == "并行新建 B"
    page.evaluate("sent[12].finish({threadId:'recent'})")
    page.click("#send")
    page.evaluate("sent[14].finish({threadId:'old',status:'unconfirmed'})")
    page.wait_for_selector("#timeline-items .msg-row")
    assert box.inner_text() == "并行新建 B"
    page.evaluate("echo(14,'recovered')")
    assert not box.count()

    # If the thread appears in the list before acknowledgement, opening
    # the real chat and typing there must not replace the first draft.
    page.click("#btn-back-threads")
    page.locator(".project-new").first.click()
    composer.fill("尚未收到回执")
    page.click("#send")
    composer.fill("创建页的草稿")
    page.click("#btn-back-threads")
    page.locator('[data-thread-id="verified"]').click()
    page.wait_for_selector("#timeline-items .msg-row")
    composer.fill("实际会话中的草稿")
    page.evaluate("sent[15].finish({threadId:'verified'})")
    page.wait_for_selector("#outbox button")
    assert composer.input_value() == "实际会话中的草稿"
    assert box.inner_text() == "创建页的草稿"
    composer.fill("")
    page.click("#outbox button")
    assert composer.input_value() == "创建页的草稿"
    assert page.evaluate("sent.length===16")


def check_questions(page):
    page.fill("#composer-input", "未发出的草稿")
    page.evaluate("""() => {
        const questions = [{title:"选择颜色",options:[{label:"蓝"},{label:"绿"}],other:true}];
        emit("item_completed",{item:{id:"ask",type:"agentMessage",questions,text:"do not duplicate"}});
    }""")
    assert "do not duplicate" not in page.inner_text("#timeline-items")
    page.locator('[data-ask="ask"] .ask-option').nth(1).click()
    assert page.locator('.ask-choice[aria-pressed="true"]').inner_text() == "绿"
    assert not page.evaluate("!!window.answers")
    page.click("#btn-close-menu")
    assert not page.evaluate("!!window.answers")
    page.locator('[data-ask="ask"] .ask-option').first.click()
    page.click(".ask-submit")
    page.wait_for_selector(".ask-done")
    assert page.evaluate("answers[0].answers") == ["蓝"]
    assert page.inner_text(".queue-card-text") == "蓝"
    page.click(".queue-actions .edit-btn")
    assert "questionItemId" not in page.inner_text("#sheet-menu")
    page.locator(".ask-choice").nth(1).click()
    page.click(".ask-submit")
    page.wait_for_selector(".ask-submit", state="detached")
    assert page.inner_text(".queue-card-text") == "绿"
    assert page.inner_text('[data-ask="ask"] .ask-status') == "回答已排队"
    edited = page.evaluate("actions.at(-1).data.text")
    assert edited.splitlines()[0] == "<send_user_message_question_reply>"
    assert json.loads(edited.splitlines()[1])[0]["answer"] == "绿"
    page.click(".queue-actions .withdraw-btn")
    page.wait_for_selector('[data-ask="ask"] .ask-custom')
    page.click('[data-ask="ask"] .ask-custom')
    assert page.is_disabled(".ask-submit")
    page.fill(".ask-fields textarea","<自定义>")
    page.click(".ask-submit")
    page.wait_for_selector(".ask-done")
    assert page.inner_text(".queue-card-text") == "<自定义>"
    page.evaluate("""emit("approval_requested", {kind:"question",requestId:"test",connectionEpoch:3,
        questions:[{title:"<img src=x>",options:[{label:"确认", description:"仅测试"}],other:false},
                   {title:"备注",options:[],other:true}]})""")
    assert not page.locator("#approvals-dock img").count()
    page.locator("#approvals-dock .ask-option").first.click()
    assert page.is_disabled(".ask-submit")
    page.fill(".ask-fields textarea","测试备注")
    page.click(".ask-submit")
    page.wait_for_selector("#approvals-dock",state="hidden")
    assert page.evaluate("answers.at(-1)") == {"answers":["确认","测试备注"],"connectionEpoch":3}
    assert page.input_value("#composer-input") == "未发出的草稿"

    page.evaluate("""() => {
        window.staleAsk=true;
        emit("item_completed",{item:{id:"later",type:"agentMessage",
            questions:[{title:"补充说明",options:[],other:true}]}});
    }""")
    page.click('[data-ask="later"] .ask-custom')
    page.fill(".ask-fields textarea", "轮次变化时保留")
    page.click(".ask-submit")
    page.wait_for_function("document.querySelector('#toast').textContent.includes('轮次已变化')")
    assert page.input_value(".ask-fields textarea") == "轮次变化时保留"
    page.evaluate("window.staleAsk=false")
    page.click(".ask-submit")
    page.wait_for_selector(".ask-submit", state="detached")
    assert page.evaluate("answers.at(-1).expectedTurnId") == "shared"


def check_home_activity(page):
    page.evaluate("""() => {
        window.threadsForTest[1].activity = "running";
        window.threadsForTest[0].activity = "approval";
        for (let n = 1; n <= 5; n++) {
            window.threadsForTest.push({...threadsForTest[2],id:"older-"+n,title:"older "+n,updatedAt:200-n,
                activity:n === 5 ? "running" : null});
        }
        window.taskMap = {old:"input",new:"running"};
    }""")
    page.click("#btn-back-threads")
    page.wait_for_selector(".thread-card .task-running")
    assert page.locator(".thread-card .task-running").all_inner_texts() == ["进行中", "进行中"]
    assert page.inner_text('[data-thread-id="old"] .pill') == "待审批"
    assert page.is_visible('[data-thread-id="older-5"]')
    toggle = page.locator(".project-toggle").first
    toggle.click()
    assert toggle.locator(".task-running").inner_text() == "1 个运行中"
    assert toggle.locator(".task-running").is_visible()
    page.clock.fast_forward(5200)
    page.wait_for_function("window.polls === 1")
    assert not page.is_visible('[data-thread-id="older-5"]')
    assert page.inner_text('[data-thread-id="old"] .pill') == "待回复"
    # A legacy bridge without liveThreadIds preserves the original list mode.
    assert page.inner_text("#shared-count") == "1"
    page.click("#shared-filter")
    assert page.locator(".thread-card-title").all_text_contents() == ["old"]
    page.evaluate("window.taskMap = {}; window.sharedIds = ['new', 'recent']")
    page.clock.fast_forward(5200)
    page.wait_for_selector(".task-running", state="detached")
    page.wait_for_function("document.querySelector('#shared-count').textContent === '2'")
    assert page.locator(".thread-card-title").all_text_contents() == ["new", "recent"]
    page.fill("#thread-filter", "recent")
    assert page.locator(".thread-card-title").all_text_contents() == ["recent"]
    page.fill("#thread-filter", "")
    page.evaluate("window.sharedIds = []")
    page.clock.fast_forward(5200)
    page.wait_for_selector("#no-results")
    assert "暂无共享会话" in page.inner_text("#no-results")
    assert page.locator(".thread-card").count() == 0
    page.click("#shared-filter")
    toggle.click()
    page.locator(".thread-card-title").first.click()
    page.wait_for_selector(".msg-row")
    polls = page.evaluate("polls")
    page.clock.fast_forward(6200)
    assert page.evaluate("polls") == polls


def check_shared_reconnect(page):
    page.fill("#composer-input", "")
    page.evaluate("""() => {
        window.liveFrame = (id, canSteer=true) => emit("snapshot", {
            thread:{id:"new"},mode:"live",codexConnected:true,activeTurnId:id,
            turns:[{id,status:"inProgress",items:[]}],approvals:[],capabilities:{canSteer},
            queue:[{id:"q",text:"待处理",editText:"待处理",revision:"r3"}]});
        liveFrame("before");
    }""")
    assert page.inner_text("#thread-mode-pill") == "共享 · 进行中"
    assert page.is_visible(".steer-btn")
    assert page.get_attribute("#send", "data-mode") == "stop"
    page.evaluate("""emit('queue_updated', {queue:[{id:'q',text:'@Tasker',
        mentions:[{isRighty:true}],revision:'bot'}]})""")
    assert page.locator(".queue-actions button").all_text_contents() == ["撤回", "编辑"]
    page.evaluate("liveFrame('before'); emit('thread_status',{statusType:'active',activeTurnId:null})")
    assert page.is_visible(".steer-btn")
    page.click("#btn-thread-menu")
    page.evaluate("emit('bridge_status',{codexConnected:false,connectionEpoch:1})")
    assert page.is_hidden(".steer-btn") and page.is_hidden("#thread-mode-pill")
    assert page.is_disabled(".withdraw-btn") and page.is_disabled("#send")
    page.evaluate("emit('bridge_status',{codexConnected:true,connectionEpoch:2})")
    assert page.is_disabled("#send") and page.is_hidden(".steer-btn")
    page.fill("#composer-input", "切网时保留")
    page.evaluate("liveFrame('after',false)")
    assert page.is_hidden(".steer-btn")
    page.click("#menu-interrupt")
    assert page.input_value("#composer-input") == "切网时保留"
    page.evaluate("liveFrame('after')")
    page.click(".steer-btn")
    page.wait_for_selector(".queue-card", state="detached")
    assert page.evaluate("actions.at(-1).data.expectedTurnId === 'after'")
    page.evaluate("""() => {
        liveFrame('beforeSwitch');
        window.dispatchEvent(new Event('righty-network-changed'));
        if (document.querySelector('.steer-btn') || !document.querySelector('#send').disabled)
            throw Error('stale controls during rejoin');
    }""")
    page.wait_for_selector("#send:enabled")
    assert page.input_value("#composer-input") == "切网时保留"
    page.fill("#composer-input", "")
    page.evaluate("""() => {
        const real = window.fetch;
        window.restoreFetch = () => { window.fetch = real; };
        window.fetch = (path, options={}) => {
            if (path.endsWith("/steer")) return new Promise((_, reject) => {
                window.loseSteer = () => reject(Error("disconnected"));
            });
            if (path.endsWith("/attachments")) return new Promise(resolve => {
                window.uploadDone = () => resolve(new Response(JSON.stringify({id:"upload"})));
            });
            if (path.endsWith("/continue")) {
                window.resumedSend = JSON.parse(options.body);
                return Promise.resolve(new Response(JSON.stringify({disposition:"started",turn:{id:"restored"}})));
            }
            if (path.endsWith("/turns")) {
                if (window.lateTurn) {
                    window.beforeResume = JSON.parse(options.body);
                    return Promise.resolve(new Response(JSON.stringify({error:"thread_not_live"}),{status:409}));
                }
                window.lateTurn = JSON.parse(options.body);
                return Promise.resolve(new Response(JSON.stringify({turn:{id:"next"}})));
            }
            return real(path,options);
        };
        liveFrame("slow");
        emit("queue_updated",{queue:[]});
    }""")
    page.set_input_files("#file-input", {"name":"doc.txt","mimeType":"text/plain","buffer":b"slow"})
    page.fill("#composer-input", "上传中")
    page.click("#send")
    page.evaluate("emit('thread_status',{statusType:'idle'}); uploadDone()")
    page.wait_for_function("window.lateTurn?.attachmentIds[0] === 'upload'")
    page.evaluate("""() => {
        emit("item_completed",{turnId:"next",item:{id:"done",type:"userMessage",
            clientId:lateTurn.clientUserMessageId,text:"上传中"}});
    }""")
    page.fill("#composer-input", "继续发送")
    page.click("#send")
    page.wait_for_function("!!window.resumedSend")
    assert page.evaluate("beforeResume.clientUserMessageId === resumedSend.clientUserMessageId")
    page.wait_for_selector("#model-picker:enabled")
    page.evaluate("""() => {
        emit("item_completed",{turnId:"restored",item:{id:"ack",type:"userMessage",
            clientId:resumedSend.clientUserMessageId,text:"继续发送"}});
        liveFrame("moving");
    }""")
    page.click(".steer-btn")
    page.wait_for_function("!!window.loseSteer")
    page.click("#btn-back-threads")
    page.locator('[data-thread-id="recent"]').click()
    page.wait_for_selector(".msg-row")
    page.evaluate("loseSteer(); restoreFetch()")
    page.wait_for_function("document.querySelector('#toast').textContent.includes('插话未确认')")
    assert page.locator("#outbox .failed").count() == 0
    page.click("#btn-back-threads")
    page.locator('[data-thread-id="new"]').click()
    page.wait_for_selector("#timeline-items .msg-row")
    assert page.inner_text("#outbox .msg-bubble") == "待处理"
    page.click("#outbox .failed button")
    assert page.input_value("#composer-input") == "待处理"
    page.fill("#composer-input", "")


def check_history(page):
    page.click("#btn-back-threads")
    page.locator(".thread-card-title").first.click()
    page.wait_for_selector(".msg-row")
    page.evaluate("""() => {
        window.scroller = document.getElementById("timeline-scroll");
        window.beforePages = [];
        const original = window.fetch;
        window.fetch = (path, options) => {
            const before = new URL(path, location.origin).searchParams.get("before");
            if (!before) return original(path, options);
            beforePages.push(before);
            return new Promise(resolve => {
                window.finishPage = (turns, older, status=200) => resolve(
                    new Response(JSON.stringify({thread:{id:"new"},turns,older}),{status}));
            });
        };
        window.turn = (id, start, count) => ({id,items:Array.from({length:count},(_,index) =>
            ({id:String(index+start), type:"userMessage", text:"message " + (index+start)}))});
        window.historyFrame = (start, count) => emit("snapshot", {thread:{id:"new"},mode:"history",
            codexConnected:true,approvals:[],queue:[],turns:[turn("t", start, count)],older:"t:"+start});
        historyFrame(20, 20);
    }""")
    page.wait_for_function("scroller.scrollTop > 200")
    assert not page.evaluate("beforePages")
    assert not page.locator("#load-older").count()
    page.evaluate("scroller.scrollTop = 125")
    page.wait_for_function("beforePages.length === 1")
    page.evaluate("scroller.scrollTop=30; scroller.dispatchEvent(new Event('scroll'))")
    assert page.evaluate("beforePages") == ["t:20"]
    anchor = page.get_by_text("message 20", exact=True)
    y = anchor.bounding_box()["y"]
    page.evaluate("finishPage([turn('t', 10, 10)], 't:10')")
    page.wait_for_function("document.querySelectorAll('.msg-row').length === 30")
    assert abs(anchor.bounding_box()["y"] - y) < 2
    page.evaluate("scroller.scrollTop = 0")
    page.wait_for_function("beforePages.length === 2")
    page.evaluate("finishPage([],null,503)")
    page.wait_for_selector("#retry-older")
    assert page.evaluate("beforePages") == ["t:20","t:10"]
    page.click("#retry-older")
    page.evaluate("finishPage([turn('previous', 0, 5), turn('t', 5, 5)], null)")
    page.wait_for_selector("#history-edge", state="hidden")
    visible = page.locator("#timeline-items .msg-bubble").all_inner_texts()
    assert [text.strip() for text in visible] == [f"message {i}" for i in range(40)], visible
    page.evaluate("scroller.scrollTop = 0; scroller.dispatchEvent(new Event('scroll'))")
    assert page.evaluate("beforePages") == ["t:20","t:10","t:10"]
    # A short page must fetch without needing a scroll gesture. Its delayed
    # result cannot leak into a subsequently opened conversation.
    page.click("#btn-back-threads")
    page.locator(".thread-card-title").first.click()
    page.wait_for_selector(".msg-row")
    page.evaluate("historyFrame(41, 1)")
    page.wait_for_function("beforePages.length === 4")
    page.evaluate("finishPage([],null,409)")
    page.wait_for_selector("#retry-older")
    streams = page.evaluate("window.streams.length")
    page.click("#retry-older")
    page.wait_for_function("n => window.streams.length > n", arg=streams)
    page.wait_for_selector("#history-edge",state="hidden")
    assert page.evaluate("beforePages.length === 4")
    page.evaluate("historyFrame(42, 1)")
    page.wait_for_function("beforePages.length === 5")
    page.click("#btn-back-threads")
    page.locator(".thread-card-title").nth(1).click()
    page.wait_for_selector(".msg-row")
    page.evaluate("finishPage([turn('t', 0, 41)], null)")
    assert "message 40" not in page.inner_text("#timeline-items")


if __name__ == "__main__":
    with sync_playwright() as playwright:
        run(playwright.chromium.launch(channel=None if os.getenv("GITHUB_ACTIONS") else "chrome", headless=True))
