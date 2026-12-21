//! Native frame and settings recipes for the Gramlot index and multi-frame browser logic.
use crate::{
    bag::{Bag, BagNode},
    kw,
    recipe::{AttrValue, Child, El, Pane, SourceReference},
};
use serde_json::{json, Value};

pub struct Frame<'a> {
    pub caption: &'a str,
    pub icon: &'a str,
    pub url: &'a str,
}

pub struct MultiFramePage<'a> {
    frames: &'a [Frame<'a>],
    section: &'a str,
    title: &'a str,
}

impl<'a> MultiFramePage<'a> {
    pub fn new(frames: &'a [Frame<'a>], section: &'a str, title: &'a str) -> Self {
        Self {
            frames,
            section,
            title,
        }
    }

    pub fn menu(bar: &mut Child<'_>, frames: &[Frame<'_>]) {
        let mut button = bar.menuline(kw! {id:"gallery-sections",caption:"^.activeCaption"});
        let mut items = button.menu(kw! {});
        for (i, frame) in frames.iter().enumerate() {
            let code = format!("frame_{i}");
            items.menuline(kw!{id:format!("multiframe-{code}"), caption:frame.caption, icon:frame.icon,
                checked:format!("^.selected.{code}"), action:"gramlot.frameManager.open", parameters:json!({"frame":code})});
        }
        bar.menuline(
            kw! {id:"multiframe-settings-button",caption:"Settings",icon:"settings",
            checked:"^.settingsOpen",action:"gramlot.frameManager.toggleSettings"},
        );
    }

    pub fn build(
        self,
        header: impl FnOnce(&mut Child<'_>),
        center: impl FnOnce(&mut Child<'_>, &[SourceReference]),
        settings: impl FnOnce(&mut Child<'_>),
    ) -> Vec<El> {
        let mut roots = Vec::new();
        let mut frame = roots.framePane(
            kw! {id:"multiframe-frame",class:"gramlot-index-frame",height:"100%",min_height:0},
        );
        let mut top=frame.contentPane(kw!{node_label:"top",region:"top",display:"flex",flex_direction:"column",datapath:"multiframe"});
        header(&mut top);
        let captions: Bag = self
            .frames
            .iter()
            .enumerate()
            .map(|(i, f)| BagNode::new(format!("frame_{i}"), json!(f.caption)))
            .collect();
        top.dataSetter(kw! {destination_path:".captions",value:captions});
        top.dataFormula(kw!{result_path:".activeCaption",formula:"captions.getItem(active)",captions:"^.captions",active:"^.active",_init:true});
        let urls: Bag = self
            .frames
            .iter()
            .enumerate()
            .map(|(i, f)| BagNode::new(format!("frame_{i}"), json!(f.url)))
            .collect();
        frame.dataSetter(kw! {datapath:"multiframe",destination_path:".urls",value:urls});
        for path in [".opened", ".selected"] {
            frame
                .dataSetter(kw! {datapath:"multiframe",destination_path:path,value:Bag::default()});
        }
        frame.dataSetter(kw!{datapath:"multiframe",destination_path:".active",value:self.frames.first().map_or(Value::Null, |_|json!("frame_0"))});
        for path in [".settingsOpen", ".showTabs"] {
            frame.dataSetter(kw! {datapath:"multiframe",destination_path:path,value:false});
        }
        let mut region = frame.contentPane(kw! {node_label:"center",region:"center"});
        let mut shell=region.div(kw!{id:"multiframe",datapath:"multiframe",class:"frame-page",height:"100vh",display:"flex",flex_direction:"column",min_height:0});
        let mut layout =
            shell.borderContainer(kw! {node_label:"frame",height:"100%",flex:"1",min_height:0});
        let mut pane = layout.contentPane(kw! {region:"center",node_label:"center"});
        pane.dataFormula(kw!{result_path:".framesClass",func:"gramlot.frameManager.framesClass",showTabs:"^.showTabs",_init:true});
        let mut tabs=pane.tabContainer(kw!{node_label:"frames",tabMode:"tabBar",height:"100%",selectedPage:"^.active",class:"^.framesClass"});
        let mut targets = Vec::new();
        for (i, f) in self.frames.iter().enumerate() {
            let code = format!("frame_{i}");
            let mut panel=tabs.contentPane(kw!{node_label:code.as_str(),pageName:code.as_str(),title:f.caption,height:"100%",overflow:"hidden",detachable:true});
            let target = SourceReference::new();
            panel.iframe(kw!{id:format!("multiframe-{code}-iframe"),src:format!("^.opened.{code}"),title:f.caption,width:"100%",height:"100%",display:"block",border:0,copy_paths:"_gramlot.settings",onStarted:format!("this.SET('.ready.{code}', true)")}).with_reference(&target);
            targets.push(target);
        }
        center(&mut pane, &targets);
        shell.dataController(kw! {func:"gramlot.frameManager.mount",_onStart:true});
        shell.dataController(
            kw! {func:"gramlot.frameManager.frameSelected",active:"^.active",_init:true},
        );
        SettingsPane::mount(
            &mut region,
            "multiframe",
            self.section,
            self.title,
            settings,
        );
        roots
    }
}

/// A guide index with a drawer, a searchable tree and a retained stack of open pages.
pub struct IndexPage<'a> {
    navigation: AttrValue,
    section: &'a str,
    title: &'a str,
}

impl<'a> IndexPage<'a> {
    pub fn new(navigation: AttrValue, section: &'a str, title: &'a str) -> Self {
        Self {
            navigation,
            section,
            title,
        }
    }

    pub fn build(
        self,
        tools: impl FnOnce(&mut Child<'_>),
        behavior: impl FnOnce(&mut Child<'_>, &SourceReference),
        settings: impl FnOnce(&mut Child<'_>),
    ) -> Vec<El> {
        let mut roots = Vec::new();
        let mut frame = roots.framePane(
            kw! {id:"index-frame",class:"gramlot-index-frame",height:"100%",min_height:0},
        );
        frame.dataSetter(
            kw! {datapath:"index",destination_path:".navigation",value:self.navigation},
        );
        frame.dataSetter(
            kw! {datapath:"index",destination_path:".navigationSelection",value:"overview"},
        );
        frame.dataSetter(kw! {datapath:"index",destination_path:".opened",value:Bag::default()});
        frame.dataSetter(kw! {datapath:"index",destination_path:".navigationOpen",value:true});
        frame.dataSetter(kw! {datapath:"index",destination_path:".settingsOpen",value:false});
        let mut region = frame.contentPane(kw! {region:"center",node_label:"center"});
        let mut shell=region.div(kw!{id:"index",datapath:"index",class:"frame-page",height:"100vh",display:"flex",flex_direction:"column",min_height:0});
        let mut layout =
            shell.borderContainer(kw! {node_label:"frame",height:"100%",flex:"1",min_height:0});
        let mut left=layout.contentPane(kw!{region:"left",node_label:"left",width:"240px",splitter:true,nodeId:"indexNavigation",drawer:"^.navigationDrawer",drawer_label:"Navigation"});
        left.dataFormula(kw!{result_path:".navigationDrawer",func:"gramlot_index.indexNavigationDrawer",open:"^.navigationOpen",_init:true});
        left.dataController(kw!{func:"gramlot_index.indexNavigationChange",subscribe_indexNavigation_closable_change:true});
        search_field(&mut left, "^.navigationSearch", true);
        let tree = SourceReference::new();
        left.tree(kw!{node_label:"tree",class:"tree-inset",storepath:".navigation",labelAttribute:"title",hideValues:true,navigation:true,selectedPath:"^.navigationSelection",searchText:"^.navigationSearch",searchAttributes:"tags"}).with_reference(&tree);
        tools(&mut left);
        let mut center = layout.contentPane(kw! {region:"center",node_label:"center"});
        center.stackContainer(kw! {node_label:"tabs",height:"100%",selectedPage:"^.active"});
        behavior(&mut shell, &tree);
        SettingsPane::build(&mut region, self.section, self.title, settings);
        roots
    }
}

fn search_field(parent: &mut Child<'_>, value: &str, index: bool) {
    let class = if index {
        "gramlot-search-field gramlot-index-search-field"
    } else {
        "gramlot-search-field"
    };
    let mut field = parent.div(kw! {class:class,connect_onkeydown:"gramlot_search.clear"});
    field.span(kw! {class:"gramlot-search-icon",aria_hidden:"true"});
    let mut input=field.input(kw!{node_label:"query",r#type:"search",value:value,default:"",live:true,placeholder:"Search",aria_label:"Search"});
    if index {
        input.set_attrs(kw! {id:"index-navigation-search",class:"gramlot-index-search"});
    }
    field.html_button(kw!{r#type:"button",class:"gramlot-search-clear",aria_label:"Clear search",title:"Clear search",connect_onclick:"gramlot_search.clear"});
}

pub struct SettingsPane;

impl SettingsPane {
    /// Mount index settings. Multi-frame pages also include the Tabs editor.
    pub fn build(
        parent: &mut Child<'_>,
        section: &str,
        title: &str,
        settings: impl FnOnce(&mut Child<'_>),
    ) {
        Self::mount(parent, "index", section, title, settings);
    }

    fn mount(
        parent: &mut Child<'_>,
        id: &str,
        section: &str,
        title: &str,
        settings: impl FnOnce(&mut Child<'_>),
    ) {
        let mut window=parent.floatingPane(kw!{id:format!("{id}-settings"),title:"Settings",datapath:id,open:"^.settingsOpen",width:"var(--gramlot-comp-settings-width, 44rem)",height:"var(--gramlot-comp-settings-height, 478px)"});
        let mut frame = window.framePane(kw! {node_label:"frame"});
        let mut root = frame
            .contentPane(kw! {node_label:"center",region:"center",padding:"12px",overflow:"auto"});
        let mut pane = root.div(kw! {datapath:id,class:"gramlot-options-pane",height:"100%"});
        let leaf = |key: &str, label: &str| BagNode::new(key, Value::Null).attr("caption", label);
        let mut sections = vec![leaf(section, title)];
        if id == "multiframe" {
            sections.push(leaf("tabs", "Tabs"));
        }
        let appearance = Bag::from([
            leaf("theme", "Theme"),
            leaf("style", "Style"),
            leaf("widgets", "Widgets"),
        ]);
        sections.push(
            BagNode::new("appearance", appearance)
                .attr("caption", "Appearance")
                .attr("navigation", true),
        );
        pane.dataSetter(kw! {destination_path:".sections",value:Bag::from_iter(sections)});
        pane.dataSetter(kw! {destination_path:".selectedPath",value:section});
        let mut layout = pane.borderContainer(kw! {class:"gramlot-options-layout",height:"100%"});
        let mut left = layout
            .contentPane(kw! {region:"left",width:"min(32%, 14rem)",splitter:true,minSize:128});
        let mut nav =
            left.nav(kw! {aria_label:"Settings",height:"100%",class:"gramlot-options-column"});
        let mut bar =
            nav.div(kw! {role:"toolbar",aria_label:"Search",class:"gramlot-options-toolbar"});
        search_field(&mut bar, "^.sectionSearch", false);
        nav.tree(kw!{searchText:"^.sectionSearch",storepath:".sections",labelAttribute:"caption",hideValues:true,selectedPath:"^.selectedPath",height:"100%"});
        let mut center = layout.contentPane(kw! {region:"center",minSize:240});
        let mut stack =
            center.stackContainer(kw! {selectedPage:"^.selectedPath",height:"100%",min_width:0});
        Self::editor(&mut stack, section, title, settings);
        if id == "multiframe" {
            Self::editor(&mut stack, "tabs", "Tabs", |pane| {
                pane.formlet(kw! {columns:1}).checkbox(
                    kw! {id:"multiframe-showTabs",lbl:"Tabs",value:"^.showTabs",mode:"switch"},
                );
            });
        }
        Self::editor(&mut stack, "appearance.theme", "Theme", |pane| {
            theme(pane, id)
        });
        Self::editor(&mut stack, "appearance.style", "Style", |pane| {
            style(pane, id)
        });
        Self::editor(&mut stack, "appearance.widgets", "Widgets", |pane| {
            widgets(pane, id)
        });
    }

    fn editor(stack: &mut Child<'_>, path: &str, title: &str, build: impl FnOnce(&mut Child<'_>)) {
        let mut page = stack.contentPane(
            kw! {pageName:path,title:title,aria_label:title,role:"region",overflow:"hidden"},
        );
        let mut column = page.div(kw! {class:"gramlot-options-column"});
        let mut bar =
            column.menu(kw! {presentation:"bar",aria_label:title,class:"gramlot-options-toolbar"});
        bar.menuline(kw! {group:true,min_width:0})
            .strong(kw! {class:"gramlot-options-title"})
            .set_text(title);
        bar.spacer(kw! {flex:1});
        if path == "appearance.style" {
            bar.set_attrs(kw! {datapath:".style"});
            bar.menuline(kw!{caption:"Reset style",icon:"undo",labelPosition:"tooltip",action:"gramlot_index.indexResetStyling"});
        } else if path == "appearance.widgets" {
            bar.set_attrs(kw! {datapath:"_gramlot.settings"});
            bar.menuline(kw!{caption:"Reset widgets",icon:"undo",labelPosition:"tooltip",action:"gramlot_index.indexResetWidgets"});
        }
        build(&mut column.contentPane(kw! {overflow:"auto",class:"gramlot-options-body"}));
    }
}

fn theme(pane: &mut Child<'_>, id: &str) {
    let mut editor = pane.div(kw! {class:"gramlot-settings-editor",data_settings_controls:true});
    let mut fields = editor.formlet(
        kw! {columns:1,lbl_position:"L",lbl_text_align:"right",box_c_width:"100%",gap:"8px 12px"},
    );
    fields.filteringSelect(kw!{id:format!("{id}-theme"),lbl:"Scheme",value:"^.theme",values:"auto:System,light:Light,dark:Dark",width:"min(100%, 12rem)",validate_notnull:true});
    fields.filteringSelect(kw!{id:format!("{id}-focusRing"),lbl:"Focus ring",value:"^.focusRing",values:"none:None,thin:Thin,dashed:Dashed,standard:Standard,custom:Custom",validate_notnull:true});
    let mut group = fields.div(kw! {class:"gramlot-focus-editor",data_preset:"^.focusRing"});
    let mut outline = group.formlet(
        kw! {datapath:".outline",columns:2,lbl_position:"TL",lbl_text_align:"left",gap:"8px 12px"},
    );
    outline.numberTextBox(kw!{id:format!("{id}-outline-width"),lbl:"Width (px)",value:"^.width",dtype:"L",min:1,max:6,validate_notnull:true});
    outline.filteringSelect(kw!{id:format!("{id}-outline-style"),lbl:"Style",value:"^.style",values:"solid:Solid,dashed:Dashed,dotted:Dotted,double:Double",validate_notnull:true});
    outline.colorpicker(kw! {id:format!("{id}-outline-color"),lbl:"Color",value:"^.color"});
    outline.numberTextBox(kw!{id:format!("{id}-outline-offset"),lbl:"Offset (px)",value:"^.offset",dtype:"L",min:-6,max:6,validate_notnull:true});
    group
        .div(kw! {class:"gramlot-focus-preview"})
        .set_text("Preview");
}

fn style(pane: &mut Child<'_>, id: &str) {
    let mut editor = pane
        .div(kw! {class:"gramlot-settings-editor",datapath:".style",data_settings_controls:true});
    let mut panel =
        editor.formlet(kw! {columns:1,lbl_position:"L",lbl_text_align:"right",gap:"2px 10px"});
    panel.filteringSelect(kw!{id:format!("{id}-baseTheme"),lbl:"Base theme",width:"min(100%, 12rem)",value:"^.name",values:"^.names",validate_notnull:true});
    panel.filteringSelect(kw!{id:format!("{id}-palette"),lbl:"Color variant",width:"min(100%, 12rem)",value:"^.palette",values:"default:Theme default,indigo:Indigo,purple:Purple,green:Green,teal:Teal,orange:Orange,red:Red,neutral:Neutral",hidden:"^.locked.palette",validate_notnull:true});
    panel.horizontalSlider(kw!{id:format!("{id}-roundness"),lbl:"Rounding",value:"^.roundness",width:"min(100%, 10rem)",min:"^.min.roundness",max:"^.max.roundness",hidden:"^.locked.roundness",step:1,live:true,thin:true});
    panel.slider2d(kw!{id:format!("{id}-density"),lbl:"Spacing",point:"^.spacing",min:-50,max:50,step:0.1,curve:"quadratic",hidden:"^.locked.density"});
    panel.horizontalSlider(kw!{id:format!("{id}-fontSize"),lbl:"Font size",value:"^.fontSize",width:"min(100%, 10rem)",min:"^.min.fontSize",max:"^.max.fontSize",hidden:"^.locked.fontSize",step:1,live:true,thin:true});
    for (key, label) in [
        ("bevel", "Curvature"),
        ("iconSize", "Icon size"),
        ("iconBoxPadding", "Icon box padding"),
        ("iconBoxRadius", "Icon box radius"),
    ] {
        let mut row = panel
            .div(kw! {lbl:label,class:"gramlot-widget-scale",hidden:format!("^.locked.{key}")});
        row.horizontalSlider(kw!{id:format!("{id}-{key}"),aria_label:label,value:format!("^.{key}"),width:"100%",min:format!("^.min.{key}"),max:format!("^.max.{key}"),step:1,live:true,thin:true});
        row.span(kw! {}).set_text(format!("^.reading.{key}"));
    }
    panel.filteringSelect(kw!{id:format!("{id}-labelPosition"),lbl:"Toolbar labels",width:"min(100%, 12rem)",value:"^.labelPosition",validate_notnull:true,values:"auto:Automatic,beside:Beside,below:Below,tooltip:Icons only"});
    panel.checkbox(kw!{id:format!("{id}-motion"),lbl:"Animations",value:"^.motion",hidden:"^.locked.motion",mode:"switch"});
}

fn widgets(pane: &mut Child<'_>, id: &str) {
    let mut editor = pane.div(kw! {class:"gramlot-settings-editor"});
    let mut preview = editor.div(kw! {class:"gramlot-widget-preview"});
    preview.textbox(kw! {id:format!("{id}-widget-preview"),lbl:"Name",value:"Ada"});
    preview.numberTextBox(kw! {lbl:"Quantity",dtype:"L",value:3});
    let mut controls=editor.formlet(kw!{datapath:"_gramlot.settings",data_settings_controls:true,columns:1,lbl_position:"L",lbl_text_align:"right",gap:"2px 10px"});
    controls.radioButtonText(kw!{id:format!("{id}-widget-variant"),lbl:"Variant",cols:2,value:"^.widgets.variant",default:"theme",values:"theme:Theme,card:Card"});
    controls.filteringSelect(kw!{id:format!("{id}-widget-position"),lbl:"Label position",value:"^.lbl_position",width:"min(100%, 12rem)",values:"TL:Top left,TC:Top center,TR:Top right,L:Left,R:Right,BL:Bottom left,BC:Bottom center,BR:Bottom right",placeholder:"Top left",validate_notnull:true});
    for (key,label,custom,choices) in [
        ("color","Label color","customColor","theme:Theme default,ink:On surface,muted:Secondary text,primary:Primary,secondary:Secondary,tertiary:Tertiary,custom:Custom"),
        ("background","Box background","customBackground","theme:Theme default,none:Transparent,surface:Surface,low:Low surface,high:High surface,primary:Primary,secondary:Secondary,tertiary:Tertiary,custom:Custom"),
        ("border","Border","customBorder","theme:Theme default,none:None,subtle:Subtle,outline:Outline,primary:Primary,strong:Strong,custom:Custom")
    ]{
        let mut row=controls.div(kw!{lbl:label,class:"gramlot-widget-color",datapath:".widgets",data_preset:format!("^.{key}")});
        row.filteringSelect(kw!{id:format!("{id}-widget-{key}"),aria_label:label,value:format!("^.{key}"),width:"100%",values:choices,default:"theme",validate_notnull:true,data_widget_sample:key,data_widget_color:format!("^.{custom}")});
        row.colorpicker(kw!{id:format!("{id}-widget-{custom}"),aria_label:label,value:format!("^.{custom}"),default:"#000000",live:true});
    }
    for (key, label) in [("radius", "Rounded"), ("shadow", "Shadow")] {
        let mut row = controls.div(kw! {lbl:label,class:"gramlot-widget-scale"});
        row.dataFormula(kw!{result_path:format!(".{key}Step"),func:"gramlot_index.indexWidgetStep",key:key,role:format!("^.widgets.{key}"),_init:true});
        row.horizontalSlider(kw!{id:format!("{id}-widget-{key}"),aria_label:label,value:format!("^.{key}Step"),width:"100%",min:-1,max:5,step:1,live:true,thin:true});
        row.dataFormula(kw!{result_path:format!(".{key}StepLabel"),func:"gramlot_index.indexWidgetStepLabel",step:format!("^.{key}Step"),_init:true});
        row.span(kw! {}).set_text(format!("^.{key}StepLabel"));
        row.dataController(kw!{func:"gramlot_index.indexSetWidgetStep",key:key,step:format!("^.{key}Step"),_userChanges:true});
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn index_builds_navigation_with_a_tree_reference() {
        let nav = Bag::from([BagNode::new("overview", Value::Null).attr("title", "Overview")]);
        let nodes = IndexPage::new(nav.into(), "gallery", "Gallery").build(
            |_| {},
            |shell, tree| {
                shell.dataController(kw! {func:"openLesson",tree:tree.node_attr()});
            },
            |_| {},
        );
        let source = crate::recipe::source(nodes).unwrap();
        let tree = source.get_node("framePane_0.center.div_0.frame.left.tree").unwrap();
        assert_eq!(tree.attrs["searchAttributes"], genro_bag::Value::from("tags"));
        assert_eq!(tree.attrs["searchText"], genro_bag::Value::from("^.navigationSearch"));
    }

    #[test]
    fn native_frames_and_settings_build_source() {
        let frames = [Frame {
            caption: "Base",
            icon: "home",
            url: "/gallery/",
        }];
        let nodes = MultiFramePage::new(&frames, "gallery", "Gallery").build(
            |top| MultiFramePage::menu(&mut top.menu(kw! {presentation:"bar"}), &frames),
            |_, targets| assert_eq!(targets.len(), 1),
            |pane| {
                pane.formlet(kw! {columns:1});
            },
        );
        let source = crate::recipe::source(nodes).unwrap();
        assert!(source.get_node("framePane_0.center").is_some());
    }
}
