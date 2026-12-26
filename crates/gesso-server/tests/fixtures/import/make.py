#!/usr/bin/env python3
"""Writes the made-up sites of the import tests, in the formats of the tools
that people move away from. Nothing here is a copy of a real site.

    python3 make.py        writes builders/*.xml and network/*.xml beside it
"""
import zlib
import json
import os
from xml.sax.saxutils import escape

HERE = os.path.dirname(os.path.abspath(__file__))


def php(value):
    """`serialize()` of PHP."""
    if value is None:
        return "N;"
    if isinstance(value, bool):
        return f"b:{int(value)};"
    if isinstance(value, int):
        return f"i:{value};"
    if isinstance(value, float):
        return f"d:{value};"
    if isinstance(value, str):
        return f's:{len(value.encode())}:"{value}";'
    pairs = enumerate(value) if isinstance(value, list) else value.items()
    inner = "".join(php(k) + php(v) for k, v in pairs)
    return f"a:{len(value)}:{{{inner}}}"


def cdata(text):
    return "<![CDATA[" + str(text).replace("]]>", "]]]]><![CDATA[>") + "]]>"


class Site:
    def __init__(self, title, url, network=None, about=""):
        self.title, self.url, self.network, self.about = title, url, network or url, about
        self.items, self.next = [], 100

    def add(self, kind, title, content="", name=None, path=None, status="publish", parent=0, meta=None, terms=(), order=0, id=None):
        self.next += 1
        id = id or self.next
        name = name if name is not None else title.lower().replace(" & ", "-").replace(" ", "-").replace("'", "")
        link = f"{self.url}/{path if path is not None else name + '/'}"
        metas = "".join(
            f"<wp:postmeta><wp:meta_key>{cdata(k)}</wp:meta_key><wp:meta_value>{cdata(v)}</wp:meta_value></wp:postmeta>"
            for k, v in (meta or {}).items()
        )
        groups = "".join(f'<category domain="{t}" nicename="{s}">{cdata(n)}</category>' for t, s, n in terms)
        upload = f"<wp:attachment_url>{cdata(content)}</wp:attachment_url>" if kind == "attachment" else ""
        body = "" if kind == "attachment" else content
        self.items.append(
            f"<item><title>{cdata(title)}</title><link>{escape(link)}</link><dc:creator>{cdata('ana')}</dc:creator>"
            f"<content:encoded>{cdata(body)}</content:encoded><excerpt:encoded>{cdata('')}</excerpt:encoded>"
            f"<wp:post_id>{id}</wp:post_id><wp:post_date_gmt>2024-05-02 08:00:00</wp:post_date_gmt>"
            f"<wp:post_modified_gmt>2025-01-10 08:00:00</wp:post_modified_gmt><wp:post_name>{cdata(name)}</wp:post_name>"
            f"<wp:status>{status}</wp:status><wp:post_parent>{parent}</wp:post_parent><wp:menu_order>{order}</wp:menu_order>"
            f"<wp:post_type>{kind}</wp:post_type>{upload}{groups}{metas}</item>\n"
        )
        return id

    def picture(self, file, alt, id=None):
        return self.add("attachment", file.rsplit(".", 1)[0], f"{self.url}/wp-content/uploads/2024/05/{file}", meta={"_wp_attachment_image_alt": alt}, id=id)

    def page(self, title, content="", **more):
        return self.add("page", title, content, **more)

    def menu(self, name, entries):
        for order, (label, id) in enumerate(entries, 1):
            self.add(
                "nav_menu_item", label, name=f"menu-{order}", order=order,
                terms=[("nav_menu", name.lower(), name)],
                meta={"_menu_item_type": "post_type", "_menu_item_object": "page", "_menu_item_object_id": id, "_menu_item_menu_item_parent": 0},
            )

    def write(self, path):
        path = os.path.join(HERE, path)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as out:
            out.write(
                '<?xml version="1.0" encoding="UTF-8" ?>\n<rss version="2.0" xmlns:excerpt="http://wordpress.org/export/1.2/excerpt/"'
                ' xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/"'
                ' xmlns:wp="http://wordpress.org/export/1.2/">\n<channel>\n'
                f"<title>{escape(self.title)}</title><link>{self.url}</link><description>{escape(self.about)}</description><language>en-US</language>"
                f"<wp:wxr_version>1.2</wp:wxr_version><wp:base_site_url>{self.network}</wp:base_site_url><wp:base_blog_url>{self.url}</wp:base_blog_url>\n"
                "<wp:author><wp:author_id>1</wp:author_id><wp:author_login>ana</wp:author_login><wp:author_email>ana@example.com</wp:author_email>"
                "<wp:author_display_name>Ana Reyes</wp:author_display_name></wp:author>\n" + "".join(self.items) + "</channel>\n</rss>\n"
            )


def block(name, attrs=None, html="", inner=""):
    told = f" {json.dumps(attrs)}" if attrs else ""
    if not html and not inner:
        return f"<!-- wp:{name}{told} /-->\n"
    return f"<!-- wp:{name}{told} -->\n{html.replace('@@', inner) if html else inner}\n<!-- /wp:{name} -->\n"


def p(text):
    return block("paragraph", None, f"<p>{text}</p>")


def h(text, level=2, **attrs):
    return block("heading", {"level": level, **attrs} if level != 2 or attrs else None, f'<h{level} class="wp-block-heading">{text}</h{level}>')


def button(text, href, **attrs):
    return block("button", attrs or None, f'<div class="wp-block-button"><a class="wp-block-button__link wp-element-button" href="{href}">{text}</a></div>')


# --- The block editor -------------------------------------------------------

def gutenberg():
    s = Site("Rust & Rye Bakery", "https://rust-rye.example", about="Bread from a wood oven")
    up = f"{s.url}/wp-content/uploads/2024/05"
    s.picture("oven.jpg", "The wood oven at night", id=11)
    s.picture("loaf.jpg", "A rye loaf", id=12)
    s.picture("team.jpg", "Four bakers", id=13)
    s.add("wp_global_styles", "Custom Styles", json.dumps({
        "version": 3, "isGlobalStylesUserThemeJSON": True,
        "settings": {
            "color": {"palette": {"theme": [
                {"slug": "base", "name": "Flour", "color": "#FFF8F0"}, {"slug": "contrast", "name": "Crust", "color": "#2B1A12"},
                {"slug": "primary", "name": "Rust", "color": "#B5482A"}, {"slug": "rye", "name": "Rye", "color": "#E8D9C3"}]}},
            "typography": {"fontFamilies": {"theme": [{"slug": "body", "name": "Lora", "fontFamily": "Lora, serif"}]},
                           "fontSizes": {"theme": [{"slug": "huge", "name": "Huge", "size": "4rem"}]}}},
        "styles": {"color": {"background": "var:preset|color|base", "text": "var:preset|color|contrast"},
                   "typography": {"fontFamily": "var:preset|font-family|body"},
                   "elements": {"button": {"color": {"background": "var:preset|color|primary"}}}}}), name="wp-global-styles-x")
    form = s.add("wpcf7_contact_form", "Order bread", "", name="order-bread", id=40, meta={
        "_hash": "a1b2c3d4e5f6a7b8", "_form": '<label> Your name [text* your-name] </label>\n<label> Your email [email* your-email] </label>\n'
        '<label> Which bread? [select bread "Rye" "Spelt" "Sourdough"] </label>\n<label> Anything else? [textarea your-message] </label>\n[submit "Send"]',
        "_mail": php({"recipient": "secret-owner@example.com"})})
    contact = s.page("Order", p("Tell us until noon, and it is ready the next morning.") + block("contact-form-7/contact-form-selector", {"id": form, "title": "Order bread"},
        '<div class="wp-block-contact-form-7-contact-form-selector">[contact-form-7 id="a1b2c3d" title="Order bread"]</div>'), id=30, meta={"_yoast_wpseo_title": "Order bread %%sep%% %%sitename%%", "_yoast_wpseo_metadesc": "Order until noon."})
    cover = block("cover", {"url": f"{up}/oven-1024x683.jpg", "id": 11, "dimRatio": 60, "overlayColor": "contrast", "minHeight": 520, "align": "full"},
        f'<div class="wp-block-cover alignfull" style="min-height:520px"><span aria-hidden="true" class="wp-block-cover__background has-contrast-background-color has-background-dim-60 has-background-dim"></span>'
        f'<img class="wp-block-cover__image-background wp-image-11" alt="" src="{up}/oven-1024x683.jpg" data-object-fit="cover"/><div class="wp-block-cover__inner-container">@@</div></div>',
        h("Bread from a wood oven", 1, textAlign="center") + p("Baked at four, <strong>warm at seven</strong>.")
        + block("buttons", {"layout": {"type": "flex", "justifyContent": "center"}}, '<div class="wp-block-buttons">@@</div>', button("Order bread", f"{s.url}/order/") + button("Our breads", "#breads", className="is-style-outline")))
    column = lambda text, width: block("column", {"width": width}, f'<div class="wp-block-column" style="flex-basis:{width}">@@</div>', text)
    breads = block("columns", {"align": "wide"}, '<div class="wp-block-columns alignwide">@@</div>',
        column(h("Rye", 3) + p("Dark, sour, keeps for a week."), "33.33%")
        + column(h("Spelt", 3) + p("Mild and nutty."), "33.33%")
        + column(h("Sourdough", 3) + p("Three days in the making."), "33.33%"))
    group = block("group", {"backgroundColor": "rye", "align": "full", "layout": {"type": "constrained"}}, '<div class="wp-block-group alignfull has-rye-background-color has-background">@@</div>',
        h("Our breads") + breads)
    media = block("media-text", {"mediaId": 13, "mediaType": "image", "mediaWidth": 40, "mediaPosition": "right"},
        f'<div class="wp-block-media-text has-media-on-the-right"><div class="wp-block-media-text__content">@@</div><figure class="wp-block-media-text__media"><img src="{up}/team.jpg" alt="" class="wp-image-13"/></figure></div>',
        h("Who we are") + p("Four bakers and one very old oven."))
    quote = block("quote", None, '<blockquote class="wp-block-quote">@@<cite>Jo, neighbour</cite></blockquote>', p("The smell alone is worth the walk."))
    folds = block("details", None, "<details class=\"wp-block-details\"><summary>Do you deliver?</summary>@@</details>", p("On Fridays, within five miles."))
    latest = block("latest-posts", {"postsToShow": 3})
    plugin = block("acme/ticker", {"speed": 3}, '<div class="acme-ticker"><p>Closed on Mondays.</p><script>alert(1)</script></div>')
    home = s.page("Home", cover + group + media + quote + folds + latest + plugin, name="home", path="", id=20)
    about = s.page("About us", p("We began in 1998 with one oven.") + h("The oven") + p("It takes <a href=\"https://rust-rye.example/order/\">two days</a> to heat."), id=21)
    s.menu("Main", [("Home", home), ("About us", about), ("Order", contact)])
    s.write("builders/gutenberg.xml")


# --- Elementor --------------------------------------------------------------

def widget(kind, **settings):
    return {"id": f"w{zlib.crc32(repr((kind, settings)).encode()) % 10**6:06}", "elType": "widget", "widgetType": kind, "settings": settings, "elements": []}


def elementor():
    s = Site("Northlight Physio", "https://northlight.example", about="Physiotherapy in three rooms")
    up = f"{s.url}/wp-content/uploads/2024/05"
    s.picture("room.jpg", "A treatment room with a large window", id=11)
    s.picture("maya.jpg", "Maya", id=12)
    s.add("elementor_library", "Default Kit", "", name="default-kit", id=5, meta={"_elementor_template_type": "kit", "_elementor_edit_mode": "builder",
        "_elementor_page_settings": php({"system_colors": [{"_id": "primary", "title": "Primary", "color": "#123B4A"}, {"_id": "text", "title": "Text", "color": "#27323A"},
            {"_id": "accent", "title": "Accent", "color": "#E07A3F"}], "custom_colors": [{"_id": "c0ffee1", "title": "Mist", "color": "#EAF1F4"}],
            "system_typography": [{"_id": "primary", "title": "Primary", "typography_font_family": "Sora"}, {"_id": "text", "title": "Text", "typography_font_family": "Inter"}]})})
    size = lambda n, unit="px": {"unit": unit, "size": n, "sizes": []}
    box = lambda n: {"unit": "px", "top": str(n), "right": "0", "bottom": str(n), "left": "0", "isLinked": False}
    col = lambda width, *widgets: {"id": f"c{width}", "elType": "column", "settings": {"_column_size": width, "_inline_size": None}, "elements": list(widgets)}
    hero = {"id": "s1", "elType": "section", "settings": {"background_background": "classic", "background_image": {"url": f"{up}/room.jpg", "id": 11},
        "background_overlay_background": "classic", "background_overlay_color": "#123B4A", "background_overlay_opacity": size(0.6), "padding": box(140)}, "elements": [col(100,
        widget("heading", title="Move without pain", header_size="h1", align="center", title_color="#FFFFFF"),
        widget("text-editor", editor="<p>Three rooms, five people, <strong>no waiting list</strong>.</p>", align="center", text_color="#FFFFFF"),
        widget("button", text="Book a first visit", link={"url": f"{s.url}/book/", "is_external": ""}, align="center", __globals__={"background_color": "globals/colors?id=accent"}))]}
    boxes = {"id": "s2", "elType": "section", "settings": {"background_background": "classic", "background_color": "#fff", "__globals__": {"background_color": "globals/colors?id=c0ffee1"}, "_element_id": "what-we-do"}, "elements": [
        col(33, widget("icon-box", selected_icon={"value": "fas fa-heart", "library": "fa-solid"}, title_text="Backs", description_text="Most people feel better after three visits.")),
        col(33, widget("icon-box", selected_icon={"value": "fas fa-dumbbell", "library": "fa-solid"}, title_text="Knees", description_text="After an operation, or before one.")),
        col(33, widget("image-box", image={"url": f"{up}/maya.jpg", "id": 12}, title_text="Maya leads the team", description_text="She still sees people every day."))]}
    flex = {"id": "x1", "elType": "container", "settings": {"content_width": "boxed", "flex_direction": "row", "flex_gap": {"column": "30", "row": "30", "unit": "px", "size": 30}}, "elements": [
        {"id": "x2", "elType": "container", "settings": {"width": size(60, "%"), "flex_direction": "column"}, "elements": [
            widget("heading", title="Good to know", header_size="h2"),
            widget("accordion", tabs=[{"tab_title": "Do I need a referral?", "tab_content": "<p>No.</p>"}, {"tab_title": "What do I bring?", "tab_content": "<p>Loose clothes.</p>"}])]},
        {"id": "x3", "elType": "container", "settings": {"width": size(40, "%")}, "elements": [
            widget("icon-list", icon_list=[{"text": "Free parking", "selected_icon": {"value": "fas fa-check"}}, {"text": "Step-free entrance", "selected_icon": {"value": "fas fa-check"}}]),
            widget("testimonial", testimonial_content="I run again.", testimonial_name="Ines", testimonial_job="Teacher"),
            widget("google_maps", address="12 Harbour Street, Portland"),
            widget("acme-countdown", title="Our open day", due_date="2025-06-01")]}]}
    home = s.page("Home", "<h1>Move without pain</h1><p>Three rooms, five people, no waiting list.</p><p>Half price until the end of May</p>", name="home", path="", id=20,
        meta={"_elementor_edit_mode": "builder", "_elementor_template_type": "wp-page", "_elementor_data": json.dumps([hero, boxes, flex])})
    form = widget("form", form_name="Book a visit", form_fields=[{"custom_id": "name", "field_type": "text", "field_label": "Name", "required": "true"}, {"custom_id": "email", "field_type": "email", "field_label": "Email", "required": "true"},
        {"custom_id": "when", "field_type": "select", "field_label": "When?", "field_options": "Morning|am\nAfternoon|pm"}, {"custom_id": "msg", "field_type": "textarea", "field_label": "What hurts?"}], button_text="Ask for a time")
    book = s.page("Book", "", id=21, meta={"_elementor_edit_mode": "builder", "_elementor_data": json.dumps([{"id": "s3", "elType": "section", "settings": {}, "elements": [col(50, widget("text-editor", editor="<p>We answer within a day.</p>")), col(50, form)]}]),
        "rank_math_title": "Book a visit %sep% %sitename%", "rank_math_description": "Morning or afternoon."})
    s.menu("Main", [("Home", home), ("Book", book)])
    s.write("builders/elementor.xml")


# --- Divi, WPBakery and Bricks ----------------------------------------------

def divi():
    s = Site("Cedar Yoga", "https://cedar.example")
    up = f"{s.url}/wp-content/uploads/2024/05"
    s.picture("hall.jpg", "The yoga hall", id=11)
    hero = (f'[et_pb_section fb_built="1" fullwidth="on"][et_pb_fullwidth_header title="Breathe out" subhead="Classes from six" button_one_text="Book a class" button_one_url="{s.url}/classes/" background_image="{up}/hall.jpg"]'
            "<p>For beginners too.</p>[/et_pb_fullwidth_header][/et_pb_section]")
    rows = ('[et_pb_section fb_built="1" background_color="#F4EFE6" custom_padding="54px|0px|54px|0px" module_id="classes"][et_pb_row column_structure="1_2,1_2"]'
            '[et_pb_column type="1_2"][et_pb_text]<h2>Morning</h2><p>Slow and long.</p>[/et_pb_text][/et_pb_column]'
            f'[et_pb_column type="1_2"][et_pb_blurb title="Evening" image="{up}/hall.jpg"]<p>Strong and short.</p>[/et_pb_blurb][/et_pb_column][/et_pb_row]'
            '[et_pb_row][et_pb_column type="4_4"][et_pb_accordion][et_pb_accordion_item title="Do I need a mat?" open="on"]<p>We have some.</p>[/et_pb_accordion_item]'
            '[et_pb_accordion_item title="Where do I change?"]<p>Downstairs.</p>[/et_pb_accordion_item][/et_pb_accordion]'
            '[et_pb_contact_form title="Ask us"][et_pb_contact_field field_id="Name" field_title="Name"][/et_pb_contact_field][et_pb_contact_field field_id="Email" field_title="Email" field_type="email"][/et_pb_contact_field]'
            '[et_pb_contact_field field_id="Message" field_title="Message" field_type="text"][/et_pb_contact_field][/et_pb_contact_form]'
            '[et_pb_countdown_timer date_time="2025-01-01"][/et_pb_countdown_timer][/et_pb_column][/et_pb_row][/et_pb_section]')
    home = s.page("Home", hero + rows, name="home", path="", id=20, meta={"_et_pb_use_builder": "on"})
    classes = s.page("Classes", "<p>Every day but Sunday.</p>", id=21)
    s.menu("Main", [("Home", home), ("Classes", classes)])
    s.write("builders/divi.xml")


def wpbakery():
    s = Site("Harbour Cycles", "https://cycles.example")
    s.picture("shop.jpg", "The shop front", id=11)
    s.picture("bike.jpg", "A blue bicycle", id=12)
    home = s.page("Home", (
        '[vc_row full_width="stretch_row" css=".vc_custom_1{background-color: #1D3557 !important;padding-top: 80px !important;padding-bottom: 80px !important;}"][vc_column]'
        '[vc_custom_heading text="Bicycles for every day" font_container="tag:h1|text_align:center|color:%23ffffff"]'
        '[vc_btn title="See our bicycles" align="center" link="url:https%3A%2F%2Fcycles.example%2Fbicycles%2F|title:Bicycles|"][/vc_column][/vc_row]'
        '[vc_row][vc_column width="2/3"][vc_column_text]<h2>Repairs</h2>\nWe mend <strong>any</strong> bicycle.\n\nMost are ready the same day.[/vc_column_text][/vc_column]'
        '[vc_column width="1/3"][vc_single_image image="11" img_size="large"][/vc_column][/vc_row]'
        '[vc_row][vc_column][vc_tta_tabs][vc_tta_section title="City" tab_id="a"][vc_column_text]Upright and quiet.[/vc_column_text][/vc_tta_section]'
        '[vc_tta_section title="Touring" tab_id="b"][vc_column_text]Strong wheels.[/vc_column_text][/vc_tta_section][/vc_tta_tabs]'
        '[vc_gallery images="11,12"][vc_raw_js]JTNDc2NyaXB0JTNFYWxlcnQlMjgxJTI5JTNDJTJGc2NyaXB0JTNF[/vc_raw_js][/vc_column][/vc_row]'), name="home", path="", id=20)
    s.write("builders/wpbakery.xml")


def bricks():
    s = Site("Olive Press", "https://olive.example")
    up = f"{s.url}/wp-content/uploads/2024/05"
    s.picture("press.jpg", "The old press", id=11)
    tree = [
        {"id": "aaaaaa", "name": "section", "parent": 0, "children": ["bbbbbb"], "settings": {"_background": {"color": {"hex": "#2F3E1E"}}, "_padding": {"top": "120", "bottom": "120"}, "_typography": {"color": {"hex": "#ffffff"}}}},
        {"id": "bbbbbb", "name": "container", "parent": "aaaaaa", "children": ["cccccc", "dddddd", "eeeeee"], "settings": {}},
        {"id": "cccccc", "name": "heading", "parent": "bbbbbb", "children": [], "settings": {"text": "Oil from one hill", "tag": "h1"}},
        {"id": "dddddd", "name": "text-basic", "parent": "bbbbbb", "children": [], "settings": {"text": "Picked in October, pressed the same day."}},
        {"id": "eeeeee", "name": "button", "parent": "bbbbbb", "children": [], "settings": {"text": "Taste it", "link": {"type": "external", "url": f"{s.url}/visit/"}, "style": "primary"}},
        {"id": "ffffff", "name": "section", "parent": 0, "children": ["gggggg"], "settings": {}},
        {"id": "gggggg", "name": "container", "parent": "ffffff", "children": ["hhhhhh", "iiiiii"], "settings": {"_direction": "row"}},
        {"id": "hhhhhh", "name": "block", "parent": "gggggg", "children": ["jjjjjj"], "settings": {"_width": "50%"}},
        {"id": "iiiiii", "name": "block", "parent": "gggggg", "children": ["kkkkkk", "llllll"], "settings": {"_width": "50%"}},
        {"id": "jjjjjj", "name": "image", "parent": "hhhhhh", "children": [], "settings": {"image": {"id": 11, "filename": "press.jpg", "size": "large", "full": f"{up}/press.jpg", "url": f"{up}/press-1024x768.jpg"}}},
        {"id": "kkkkkk", "name": "text", "parent": "iiiiii", "children": [], "settings": {"text": "<h2>Visit us</h2><p>Every Saturday at ten.</p>"}},
        {"id": "llllll", "name": "accordion", "parent": "iiiiii", "children": [], "settings": {"accordions": [{"title": "Is there parking?", "content": "<p>Under the trees.</p>"}]}},
    ]
    s.page("Home", "", name="home", path="", id=20, meta={"_bricks_editor_mode": "bricks", "_bricks_page_content_2": php(tree)})
    s.page("Visit", "<p>Every Saturday at ten.</p>", id=21)
    s.write("builders/bricks.xml")


# --- Twelve locations of one brand, each a site of a network ----------------

TOWNS = [
    # town, street, postcode, phone, who leads it, what it leaves out, what only it has
    ("Austin", "210 Congress Avenue", "78701", "(512) 555-0110", "Dr. Lena Ortiz", (), "live-music"),
    ("Dallas", "18 Elm Street", "75201", "(214) 555-0111", "Dr. Omar Reed", (), None),
    ("Houston", "77 Bayou Road", "77002", "(713) 555-0112", "Dr. Priya Nair", (), None),
    ("Denver", "5 Larimer Square", "80202", "(303) 555-0113", "Dr. Tom Abel", ("Braces",), None),
    ("Boulder", "31 Pearl Street", "80302", "(720) 555-0114", "Dr. Ana Wolf", (), None),
    ("Phoenix", "900 Camelback Road", "85012", "(602) 555-0115", "Dr. Ruth Hale", (), None),
    ("Tucson", "14 Fourth Avenue", "85705", "(520) 555-0116", "Dr. Leo Banks", ("Braces",), None),
    ("Portland", "62 Alder Street", "97205", "(503) 555-0117", "Dr. Mia Chen", (), "sedation"),
    ("Seattle", "128 Pike Place", "98101", "(206) 555-0118", "Dr. Ian Frost", (), None),
    ("Boise", "9 Grove Street", "83702", "(208) 555-0119", "Dr. Eva Lund", (), None),
    ("Omaha", "44 Howard Street", "68102", "(402) 555-0120", "Dr. Sam Doyle", (), None),
    ("Tulsa", "3 Boston Avenue", "74103", "(918) 555-0121", "Dr. Kim Vargas", (), None),
]
REGIONS = {"Austin": "Texas", "Dallas": "Texas", "Houston": "Texas", "Denver": "Colorado", "Boulder": "Colorado", "Phoenix": "Arizona", "Tucson": "Arizona",
           "Portland": "Oregon", "Seattle": "Washington", "Boise": "Idaho", "Omaha": "Nebraska", "Tulsa": "Oklahoma"}
SERVICES = [("Check-up", "Twice a year, half an hour.", "$90"), ("Cleaning", "Gentle, with a polish at the end.", "$120"), ("Braces", "From the age of eleven.", "from $2,900"), ("Whitening", "One visit, two shades.", "$350")]


def location(at):
    town, street, postcode, phone, dentist, without, only = TOWNS[at]
    slug = town.lower()
    mail = f"{slug}@brightside.example"
    s = Site(f"Brightside Dental {town}", f"https://brightside.example/{slug}", "https://brightside.example", f"Your dentist in {town}")
    up = f"{s.url}/wp-content/uploads/sites/{at + 2}/2024/05"
    s.add("attachment", "front", f"{up}/front.jpg", meta={"_wp_attachment_image_alt": f"The practice in {town}"}, id=11)
    digits = "+1" + "".join(c for c in phone if c.isdigit())
    group = lambda inner, **attrs: block("group", {"align": "full", "layout": {"type": "constrained"}, **attrs}, '<div class="wp-block-group alignfull">@@</div>', inner)
    home = group(h(f"Your dentist in {town}", 1) + p(f"Call us on <a href=\"tel:{digits}\">{phone}</a> or visit us at {street}, {town}.")
                 + block("buttons", None, '<div class="wp-block-buttons">@@</div>', button("Book a visit", f"{s.url}/contact/")), backgroundColor="primary")
    home += group(h("Why people stay with us") + p("No waiting, no lectures, and somebody who remembers your name."))
    home += group(h("Who looks after you") + p(f"{dentist} leads the team in {town}."))
    if only == "live-music":
        home += group(h("Live music on Fridays") + p("Every first Friday a band from the street plays in our waiting room."), backgroundColor="secondary")
    if only == "sedation":
        home += group(h("Asleep if you like") + p("Here we also work while you sleep. Ask for it when you call."))
    hours = "Monday to Friday 8am - 5pm" if town != "Seattle" else "Monday to Saturday 7am - 6pm"
    front = s.page("Home", home, name="home", path="", id=20)
    about = s.page("About Brightside", p("Brightside began in 2009 with two chairs. Today we look after sixty thousand people.")
                   + h("What we promise") + p("You know the price before we start."), id=21)
    contact = s.page("Contact", p(f"{street}<br>{town}, {REGIONS[town]} {postcode}") + p(f"Phone: {phone}<br>Email: <a href=\"mailto:{mail}\">{mail}</a>") + h("Opening hours") + p(hours), id=22)
    parent = s.page("Services", p("Everything for healthy teeth."), id=23)
    for i, (name, about_it, price) in enumerate(SERVICES):
        if name in without:
            continue
        price = "$140" if (name, town) == ("Cleaning", "Seattle") else price
        s.page(name, p(about_it) + p(f"Price: {price}"), parent=parent, path=f"services/{name.lower()}/", id=30 + i)
    s.menu("Main", [("Home", front), ("About", about), ("Services", parent), ("Contact", contact)])
    s.write(f"network/{slug}.xml")


def network():
    s = Site("Brightside Dental", "https://brightside.example", about="Dentists in twelve towns")
    s.page("Home", p("Brightside Dental has twelve practices.") + p("Find the one near you."), name="home", path="", id=20)
    s.page("Press", p("Write to press@brightside.example."), id=21)
    s.write("network/main.xml")
    for at in range(len(TOWNS)):
        location(at)


# --- One site where each location is an entry, with fields of ACF -----------

def acf():
    s = Site("Copper Kettle", "https://kettle.example", about="Coffee in three towns")
    s.picture("lyon.jpg", "Our shop in Lyon Street", id=11)
    group = s.add("acf-field-group", "Location", php({"location": []}), name="group_loc", id=50)
    kinds = [("field_addr", "Address", "address", {"type": "google_map"}), ("field_phone", "Phone", "phone", {"type": "text"}), ("field_mail", "Email", "email_address", {"type": "email"}),
             ("field_photo", "Shop photo", "shop_photo", {"type": "image", "return_format": "id"}), ("field_hours", "Opening hours", "opening_hours", {"type": "repeater"}),
             ("field_day", "Day", "day", {"type": "select", "choices": {"mon": "Monday", "sat": "Saturday"}}), ("field_open", "Opens", "opens", {"type": "time_picker"}), ("field_close", "Closes", "closes", {"type": "time_picker"}),
             ("field_team", "Team", "team", {"type": "repeater"}), ("field_tn", "Name", "name", {"type": "text"}), ("field_tj", "Job", "job", {"type": "text"})]
    inside = {"field_day": "field_hours", "field_open": "field_hours", "field_close": "field_hours", "field_tn": "field_team", "field_tj": "field_team"}
    ids = {}
    for i, (key, label, name, settings) in enumerate(kinds):
        parent = ids.get(inside.get(key), group)
        ids[key] = s.add("acf-field", label, php(settings), name=key, parent=parent, id=60 + i)
        s.items[-1] = s.items[-1].replace("<excerpt:encoded><![CDATA[]]>", f"<excerpt:encoded><![CDATA[{name}]]>")
    for at, (town, street, postcode, phone) in enumerate([("Ashford", "4 Lyon Street", "TN23 1AA", "01233 555010"), ("Bath", "9 Mill Lane", "BA1 1AA", "01225 555011"), ("Kendal", "2 Kent Side", "LA9 4AA", "01539 555012")]):
        s.add("store", f"Copper Kettle {town}", f"<p>Our shop in {town} has a garden.</p>", path=f"store/{town.lower()}/", name=town.lower(), id=80 + at, meta={
            "address": php({"address": f"{street}, {town} {postcode}, UK", "lat": 51.1 + at, "lng": 0.8 - at, "street_number": street.split(" ")[0], "street_name": street.split(" ", 1)[1], "city": town, "post_code": postcode, "country": "United Kingdom"}), "_address": "field_addr",
            "phone": phone, "_phone": "field_phone", "email_address": f"{town.lower()}@kettle.example", "_email_address": "field_mail", "shop_photo": "11", "_shop_photo": "field_photo",
            "opening_hours": "2", "_opening_hours": "field_hours", "opening_hours_0_day": "mon", "_opening_hours_0_day": "field_day", "opening_hours_0_opens": "08:00:00", "_opening_hours_0_opens": "field_open", "opening_hours_0_closes": "17:30:00", "_opening_hours_0_closes": "field_close",
            "opening_hours_1_day": "sat", "_opening_hours_1_day": "field_day", "opening_hours_1_opens": "09:00:00", "_opening_hours_1_opens": "field_open", "opening_hours_1_closes": "13:00:00", "_opening_hours_1_closes": "field_close",
            "team": "1", "_team": "field_team", "team_0_name": "Ola", "_team_0_name": "field_tn", "team_0_job": "Roaster", "_team_0_job": "field_tj"})
    s.page("Home", "<p>Coffee in three towns.</p>", name="home", path="", id=20)
    s.page("Catering", "<p>We come to you.</p>", id=21, meta={"intro_line": "From ten people", "_intro_line": "field_x", "minimum": "10", "_minimum": "field_y"})
    # A page put together out of rows of fields.
    s.page("Beans", "", id=22, meta={
        "sections": php(["hero", "cards"]), "_sections": "field_flex",
        "sections_0_headline": "Roasted on Mondays", "_sections_0_headline": "field_h", "sections_0_text": "<p>We roast in <strong>small</strong> lots.</p>", "_sections_0_text": "field_t", "sections_0_photo": "11", "_sections_0_photo": "field_photo",
        "sections_1_headline": "Take some home", "_sections_1_headline": "field_h", "sections_1_text": "<p>In bags of 250 g.</p>", "_sections_1_text": "field_t",
        "wide": "1", "_wide": "field_w"})
    s.write("builders/acf.xml")


for make in (gutenberg, elementor, divi, wpbakery, bricks, network, acf):
    make()
