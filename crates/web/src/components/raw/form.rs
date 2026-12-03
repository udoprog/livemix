//! A form for a stored value whose schema type is an object, a list or a
//! tagged union, drawn one labelled control per member and edited as patches
//! to the whole value.

use std::fmt::Write as _;

use api::Value;
use api::schema::{Field, Schema, Type, Union, Variant};
use musli::alloc::Global;
use musli::value::Any;
use sockel::{Align, ClusterProps, Gap, Justify, stack};
use yew::prelude::*;

use crate::class;
use crate::components::{Choice, Number, NumberField, Select, TextInput};
use crate::l10n::{Phrases, args};

use super::typed::{self, Control, Typed};

/// How deep a default is filled in, so a union whose first variant holds
/// itself still ends.
const MAX_DEPTH: usize = 16;

/// The bounds a number field is held to where its schema gives none: far past
/// anything stored, and still written as a plain number.
const UNBOUNDED: f64 = 1e15;

/// A stored value as the form edits it: maps keyed by text and lists, down to
/// leaves kept as they were read, so a number keeps the way it was written.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tree {
    Leaf(Value),
    List(Vec<Tree>),
    Map(Vec<(String, Tree)>),
}

impl Tree {
    /// The tree of `value`, or `None` where a map is keyed by something other
    /// than text.
    pub(super) fn of(value: &Value) -> Option<Self> {
        Some(match value.as_any() {
            Any::Sequence(items) => Self::List(items.iter().map(Self::of).collect::<Option<_>>()?),
            Any::Map(entries) => Self::Map(
                entries
                    .iter()
                    .map(|(key, value)| Some((key.as_str()?.to_owned(), Self::of(value)?)))
                    .collect::<Option<_>>()?,
            ),
            Any::Option(Some(inner)) => Self::of(inner)?,
            _ => Self::Leaf(value.clone()),
        })
    }

    /// The value this tree is.
    pub(super) fn to_value(&self) -> Option<Value> {
        Some(match self {
            Self::Leaf(value) => value.clone(),
            Self::List(items) => Value::from(
                items
                    .iter()
                    .map(Self::to_value)
                    .collect::<Option<Vec<_>>>()?,
            ),
            Self::Map(entries) => {
                let entries = entries
                    .iter()
                    .map(|(key, value)| Some((Value::from(key.clone()), value.to_value()?)))
                    .collect::<Option<Vec<_>>>()?;

                Value::new_map_in(entries, Global::new()).ok()?
            }
        })
    }

    fn null() -> Self {
        Self::Leaf(Value::empty())
    }

    fn is_null(&self) -> bool {
        matches!(self, Self::Leaf(value) if typed::is_null(value))
    }

    fn member(&self, name: &str) -> Option<&Tree> {
        match self {
            Self::Map(entries) => entries
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn leaf(&self) -> Option<&Value> {
        match self {
            Self::Leaf(value) => Some(value),
            _ => None,
        }
    }

    /// The node at `path`, making any member of a map along it that is not
    /// there yet.
    fn node_mut(&mut self, path: &[Step]) -> Option<&mut Tree> {
        let Some((first, rest)) = path.split_first() else {
            return Some(self);
        };

        if self.is_null() && matches!(first, Step::Field(_)) {
            *self = Self::Map(Vec::new());
        }

        let next = match (self, first) {
            (Self::Map(entries), Step::Field(name)) => {
                match entries.iter().position(|(key, _)| key == name) {
                    Some(at) => entries.get_mut(at).map(|(_, value)| value)?,
                    None => {
                        entries.push((name.clone(), Self::null()));
                        entries.last_mut().map(|(_, value)| value)?
                    }
                }
            }
            (Self::List(items), Step::Index(at)) => items.get_mut(*at)?,
            _ => return None,
        };

        next.node_mut(rest)
    }
}

/// One step into a value.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Step {
    Field(String),
    Index(usize),
}

/// A place in a value, written the way a person reads it:
/// `rule.rules[0].property`.
fn spelled(path: &[Step]) -> String {
    let mut out = String::new();

    for step in path {
        match step {
            Step::Field(name) => {
                if !out.is_empty() {
                    out.push('.');
                }

                out.push_str(name);
            }
            Step::Index(at) => {
                _ = write!(out, "[{at}]");
            }
        }
    }

    out
}

/// One change the form makes.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Edit {
    /// Put this in place of what is there.
    Set(Tree),
    /// Leave a member of an object out, or hold nothing elsewhere.
    Clear,
    /// Add an entry at the end of a list.
    Push(Tree),
    Remove(usize),
    /// Swap an entry with the one after it.
    Swap(usize),
    /// Pick another variant of a union, filling in the members it needs that
    /// are not there. Members of the old variant stay until the value is
    /// saved, so picking it again gives them back.
    Variant {
        tag: String,
        name: String,
        fill: Vec<(String, Tree)>,
    },
}

/// One change at one place in a value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Patch {
    pub(super) path: Vec<Step>,
    pub(super) edit: Edit,
}

impl Patch {
    /// Make the change, reporting whether it could be made.
    pub(super) fn apply(&self, tree: &mut Tree) -> bool {
        if let Edit::Clear = self.edit {
            let Some((last, parent)) = self.path.split_last() else {
                *tree = Tree::null();
                return true;
            };

            let Some(parent) = tree.node_mut(parent) else {
                return false;
            };

            match (parent, last) {
                (Tree::Map(entries), Step::Field(name)) => entries.retain(|(key, _)| key != name),
                (Tree::List(items), Step::Index(at)) => {
                    let Some(item) = items.get_mut(*at) else {
                        return false;
                    };

                    *item = Tree::null();
                }
                _ => return false,
            }

            return true;
        }

        let Some(node) = tree.node_mut(&self.path) else {
            return false;
        };

        match &self.edit {
            Edit::Clear => return false,
            Edit::Set(value) => *node = value.clone(),
            Edit::Push(entry) => match node {
                Tree::List(items) => items.push(entry.clone()),
                node if node.is_null() => *node = Tree::List(vec![entry.clone()]),
                _ => return false,
            },
            Edit::Remove(at) => {
                let Tree::List(items) = node else {
                    return false;
                };

                if *at >= items.len() {
                    return false;
                }

                items.remove(*at);
            }
            Edit::Swap(at) => {
                let Tree::List(items) = node else {
                    return false;
                };

                if at + 1 >= items.len() {
                    return false;
                }

                items.swap(*at, at + 1);
            }
            Edit::Variant { tag, name, fill } => {
                if node.is_null() {
                    *node = Tree::Map(Vec::new());
                }

                let Tree::Map(entries) = node else {
                    return false;
                };

                let tag_value = Tree::Leaf(Value::from(name.clone()));

                match entries.iter_mut().find(|(key, _)| key == tag) {
                    Some((_, value)) => *value = tag_value,
                    None => entries.insert(0, (tag.clone(), tag_value)),
                }

                for (field, value) in fill {
                    if !entries.iter().any(|(key, _)| key == field) {
                        entries.push((field.clone(), value.clone()));
                    }
                }
            }
        }

        true
    }
}

/// The variant of `union` a tree is, by its tag.
fn variant_of<'a>(union: &'a Union, tree: &Tree) -> Option<&'a Variant> {
    let tag = tree.member(&union.tag)?.leaf()?.as_str()?;
    union.variants.iter().find(|variant| variant.name == tag)
}

/// Whether a member of type `ty` may be left out of its object.
fn optional(schema: &Schema, ty: &Type) -> bool {
    matches!(schema.resolve(ty), Some(Type::Optional(_)))
}

/// Whether `tree` can be shown in the form for `ty` without being changed.
/// A union may still hold members of its other variants, which the form does
/// not show and saving drops; any other member the type does not name does
/// not fit.
pub(super) fn fits(schema: &Schema, ty: &Type, tree: &Tree) -> bool {
    let Some(ty) = schema.resolve(ty) else {
        return false;
    };

    match (ty, tree) {
        (Type::Optional(_), tree) if tree.is_null() => true,
        (Type::Optional(inner), tree) => fits(schema, inner, tree),
        (Type::List(of), Tree::List(items)) => items.iter().all(|item| fits(schema, of, item)),
        (Type::Object(fields), Tree::Map(entries)) => {
            members_fit(schema, fields, None, &[], entries)
        }
        (Type::Union(union), Tree::Map(entries)) => {
            let Some(variant) = variant_of(union, tree) else {
                return false;
            };

            members_fit(
                schema,
                &variant.fields,
                Some(&union.tag),
                &union.variants,
                entries,
            )
        }
        (_, Tree::Leaf(value)) => Typed::of(schema, ty)
            .is_some_and(|typed| !typed.control.is_form() && typed.fits(schema, value)),
        _ => false,
    }
}

fn members_fit(
    schema: &Schema,
    fields: &[Field],
    tag: Option<&str>,
    others: &[Variant],
    entries: &[(String, Tree)],
) -> bool {
    for (at, (name, value)) in entries.iter().enumerate() {
        if entries.iter().take(at).any(|(seen, _)| seen == name) {
            return false;
        }

        if tag == Some(name.as_str()) {
            continue;
        }

        match fields.iter().find(|field| field.name == *name) {
            Some(field) => {
                if !fits(schema, &field.ty, value) {
                    return false;
                }
            }
            None => {
                let elsewhere = others
                    .iter()
                    .any(|variant| variant.fields.iter().any(|field| field.name == *name));

                if !elsewhere {
                    return false;
                }
            }
        }
    }

    fields.iter().all(|field| {
        entries.iter().any(|(name, _)| *name == field.name) || optional(schema, &field.ty)
    })
}

/// `tree` as it is saved: each union keeps only its tag and the members of
/// the variant it is, so what another variant left behind goes.
pub(super) fn normalize(schema: &Schema, ty: &Type, tree: &Tree) -> Tree {
    let Some(ty) = schema.resolve(ty) else {
        return tree.clone();
    };

    let kept = |fields: &[Field], keep: &dyn Fn(&str) -> bool, entries: &[(String, Tree)]| {
        Tree::Map(
            entries
                .iter()
                .filter(|(name, _)| keep(name))
                .map(|(name, value)| {
                    let value = match fields.iter().find(|field| field.name == *name) {
                        Some(field) => normalize(schema, &field.ty, value),
                        None => value.clone(),
                    };

                    (name.clone(), value)
                })
                .collect(),
        )
    };

    match (ty, tree) {
        (Type::Optional(_), tree) if tree.is_null() => tree.clone(),
        (Type::Optional(inner), tree) => normalize(schema, inner, tree),
        (Type::List(of), Tree::List(items)) => Tree::List(
            items
                .iter()
                .map(|item| normalize(schema, of, item))
                .collect(),
        ),
        (Type::Object(fields), Tree::Map(entries)) => kept(fields, &|_| true, entries),
        (Type::Union(union), Tree::Map(entries)) => {
            let Some(variant) = variant_of(union, tree) else {
                return tree.clone();
            };

            let keep = |name: &str| {
                name == union.tag || variant.fields.iter().any(|field| field.name == name)
            };

            kept(&variant.fields, &keep, entries)
        }
        _ => tree.clone(),
    }
}

/// A value of `ty` to start from: the least a member can hold, the first
/// choice, the first variant, and nothing where it may hold nothing.
pub(super) fn default(schema: &Schema, ty: &Type) -> Tree {
    fill(schema, ty, 0)
}

fn fill(schema: &Schema, ty: &Type, depth: usize) -> Tree {
    let Some(ty) = schema.resolve(ty).filter(|_| depth < MAX_DEPTH) else {
        return Tree::null();
    };

    let start = |range: &api::schema::Range| match (range.min, range.max) {
        (Some(min), _) if min > 0.0 => min,
        (_, Some(max)) if max < 0.0 => max,
        _ => 0.0,
    };

    match ty {
        Type::Bool => Tree::Leaf(Value::from(false)),
        Type::Integer(range) => Tree::Leaf(Value::i64(start(range) as i64)),
        Type::Number(range) => Tree::Leaf(Value::f64(start(range))),
        Type::String { .. } => Tree::Leaf(Value::from(String::new())),
        Type::Enum(values) => values
            .first()
            .map_or_else(Tree::null, |value| Tree::Leaf(value.value())),
        Type::Optional(_) | Type::Ref(_) => Tree::null(),
        Type::List(_) => Tree::List(Vec::new()),
        Type::Object(fields) => Tree::Map(members(schema, fields, depth)),
        Type::Union(union) => {
            let Some(variant) = union.variants.first() else {
                return Tree::null();
            };

            let mut entries = vec![(
                union.tag.clone(),
                Tree::Leaf(Value::from(variant.name.clone())),
            )];
            entries.extend(members(schema, &variant.fields, depth));
            Tree::Map(entries)
        }
    }
}

/// The members of an object that may not be left out, each at its default.
fn members(schema: &Schema, fields: &[Field], depth: usize) -> Vec<(String, Tree)> {
    fields
        .iter()
        .filter(|field| !optional(schema, &field.ty))
        .map(|field| (field.name.clone(), fill(schema, &field.ty, depth + 1)))
        .collect()
}

/// A scalar control showing `current`, sending what it is set to.
pub(super) fn scalar(
    l10n: &Phrases,
    typed: Typed<'_>,
    current: Option<&Value>,
    onset: Callback<Value>,
) -> Html {
    match typed.control {
        Control::Switch => {
            let on = current.and_then(|v| v.as_bool()).unwrap_or(false);

            html! {
                <sockel::Switch
                    {on}
                    testid="raw-switch"
                    on_change={onset.reform(Value::from)}
                />
            }
        }
        Control::Choice(values) => {
            let chosen = current.and_then(|v| values.iter().position(|choice| choice.matches(v)));

            let options = values
                .iter()
                .enumerate()
                .map(|(at, choice)| {
                    Choice::new(Some(at), choice.name.clone()).key(choice.name.clone())
                })
                .collect::<Vec<_>>();

            let values = values.to_vec();

            let onchange = Callback::from(move |at: Option<usize>| {
                if let Some(choice) = at.and_then(|at| values.get(at)) {
                    onset.emit(choice.value());
                }
            });

            html! {
                <Select<Option<usize>>
                    current={chosen}
                    {options}
                    current_label={chosen.is_none().then(|| AttrValue::from(l10n.text("raw-unset")))}
                    prompt={l10n.text("raw-choice-prompt")}
                    test="raw-choice"
                    {onchange}
                />
            }
        }
        Control::Integer(range) => {
            let value = current.and_then(typed::integer);
            let bound = |bound: Option<f64>, or: i64| bound.map_or(or, |b| b as i64);
            let number = Number::new(
                value,
                bound(range.min, i64::MIN),
                bound(range.max, i64::MAX),
            );

            html! {
                <NumberField<i64>
                    number={presented(number, range)}
                    on_commit={onset.reform(Value::i64)}
                />
            }
        }
        Control::Number(range) => {
            let value = current.and_then(|v| v.as_f64());
            let number = Number::new(
                value,
                range.min.unwrap_or(-UNBOUNDED),
                range.max.unwrap_or(UNBOUNDED),
            );

            html! {
                <NumberField<f64>
                    number={presented(number, range)}
                    on_commit={onset.reform(Value::f64)}
                />
            }
        }
        Control::Text => {
            let text = current
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();

            html! {
                <TextInput
                    class={class::FILL}
                    value={text}
                    test="raw-text"
                    oninput={onset.reform(Value::from)}
                />
            }
        }
        Control::Form(_) => Html::default(),
    }
}

/// The press that leaves `what` holding nothing.
pub(super) fn clear_press(l10n: &Phrases, what: String, onclick: Callback<MouseEvent>) -> Html {
    html! {
        <sockel::Button
            class={classes!(class::JOINED_PRESS, class::RAW_PRESS)}
            icon={html! { <icon name="backspace" /> }}
            testid="raw-clear"
            title={l10n.msg("raw-clear-hint", &args([("key", what)]))}
            {onclick}
        />
    }
}

/// A row's number field, stepping and read the way its schema says.
fn presented<T: 'static>(number: Number<T>, range: &api::schema::Range) -> Number<T> {
    let number = number.test("raw-number");

    let number = match range.step {
        Some(step) => number.step(step.to_string()),
        None => number,
    };

    match &range.unit {
        Some(unit) => number.unit(unit.clone()),
        None => number,
    }
}

/// The form of one stored value, sending each change as a [`Patch`].
pub(super) struct Form<'a> {
    pub(super) schema: &'a Schema,
    pub(super) l10n: &'a Phrases,
    pub(super) onpatch: Callback<Patch>,
}

impl Form<'_> {
    /// The whole form for a value of the structured type `ty`.
    pub(super) fn view(&self, ty: &Type, tree: &Tree) -> Html {
        html! {
            <div class={classes!(stack(Gap::Snug), class::RAW_FORM)} data-test="raw-form">
                {self.body(ty, tree, &[])}
            </div>
        }
    }

    fn send(&self, path: &[Step], edit: Edit) -> Callback<MouseEvent> {
        let patch = Patch {
            path: path.to_vec(),
            edit,
        };

        self.onpatch.reform(move |_: MouseEvent| patch.clone())
    }

    /// What a structured value holds, one labelled line or group per member.
    fn body(&self, ty: &Type, tree: &Tree, path: &[Step]) -> Html {
        let Some(ty) = self.schema.resolve(ty) else {
            return Html::default();
        };

        let ty = match ty {
            Type::Optional(inner) => match self.schema.resolve(inner) {
                Some(inner) => inner,
                None => return Html::default(),
            },
            ty => ty,
        };

        match ty {
            Type::Object(fields) => self.members(fields, tree, path),
            Type::Union(union) => {
                let mut at = path.to_vec();
                at.push(Step::Field(union.tag.clone()));

                let variant = variant_of(union, tree);

                html! {
                    <>
                        <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::RAW_FORM_LINE)} data-test="raw-form-field" data-path={spelled(&at)}>
                            <span class={class::RAW_FORM_LABEL}>{union.tag.clone()}</span>
                            <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RAW_FORM_CONTROL)}>
                                {self.variant(union, variant, path)}
                            </div>
                        </div>

                        if let Some(variant) = variant {
                            {self.members(&variant.fields, tree, path)}
                        }
                    </>
                }
            }
            Type::List(of) => {
                let items = match tree {
                    Tree::List(items) => items.as_slice(),
                    _ => &[],
                };

                let count = items.len();

                let entries = items.iter().enumerate().map(|(at, item)| {
                    let mut here = path.to_vec();
                    here.push(Step::Index(at));

                    let presses = html! {
                        <>
                            <sockel::Button
                                class={classes!(class::JOINED_PRESS, class::RAW_PRESS)}
                                icon={html! { <icon name="arrow-up" /> }}
                                testid="raw-form-up"
                                disabled={at == 0}
                                title={self.l10n.text("raw-form-up-hint")}
                                onclick={self.send(path, Edit::Swap(at.saturating_sub(1)))}
                            />
                            <sockel::Button
                                class={classes!(class::JOINED_PRESS, class::RAW_PRESS)}
                                icon={html! { <icon name="arrow-down" /> }}
                                testid="raw-form-down"
                                disabled={at + 1 >= count}
                                title={self.l10n.text("raw-form-down-hint")}
                                onclick={self.send(path, Edit::Swap(at))}
                            />
                            <sockel::Button
                                class={classes!(class::JOINED_PRESS, class::JOINED_PRESS_DANGER, class::RAW_PRESS)}
                                icon={html! { <icon name="trash" class={class::DANGER} /> }}
                                testid="raw-form-remove"
                                title={self.l10n.text("raw-form-remove-hint")}
                                onclick={self.send(path, Edit::Remove(at))}
                            />
                        </>
                    };

                    let label = self
                        .l10n
                        .msg("raw-form-entry", &args([("number", (at + 1).to_string())]));

                    self.member(label, of, Some(item), &here, presses)
                });

                let entry = default(self.schema, of);

                html! {
                    <>
                        { for entries }

                        <button
                            type="button"
                            class={class::RAW_FORM_ADD}
                            data-test="raw-form-add"
                            data-path={spelled(path)}
                            onclick={self.send(path, Edit::Push(entry))}
                        >
                            <icon name="plus" />
                            <span>{self.l10n.text("raw-form-add")}</span>
                        </button>
                    </>
                }
            }
            _ => Html::default(),
        }
    }

    fn members(&self, fields: &[Field], tree: &Tree, path: &[Step]) -> Html {
        let lines = fields.iter().map(|field| {
            let mut here = path.to_vec();
            here.push(Step::Field(field.name.clone()));

            self.member(
                field.name.clone(),
                &field.ty,
                tree.member(&field.name),
                &here,
                Html::default(),
            )
        });

        html! { { for lines } }
    }

    /// One labelled member: a line holding its control where it is a scalar,
    /// else a group holding its own members under its label.
    fn member(
        &self,
        label: String,
        ty: &Type,
        tree: Option<&Tree>,
        path: &[Step],
        presses: Html,
    ) -> Html {
        let spelled = spelled(path);
        let label = html! { <span class={class::RAW_FORM_LABEL}>{label}</span> };
        let present = tree.filter(|tree| !tree.is_null());

        let Some(typed) = Typed::of(self.schema, ty) else {
            return html! {
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::RAW_FORM_LINE)} data-test="raw-form-field" data-path={spelled}>
                    {label}
                    {presses}
                </div>
            };
        };

        let clear = (typed.optional && present.is_some())
            .then(|| clear_press(self.l10n, spelled.clone(), self.send(path, Edit::Clear)));

        let Control::Form(inner) = typed.control else {
            let path = path.to_vec();
            let onset = self.onpatch.reform(move |value: Value| Patch {
                path: path.clone(),
                edit: Edit::Set(Tree::Leaf(value)),
            });

            return html! {
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::RAW_FORM_LINE)} data-test="raw-form-field" data-path={spelled}>
                    {label}
                    <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RAW_FORM_CONTROL)}>
                        {scalar(self.l10n, typed, present.and_then(Tree::leaf), onset)}
                        {clear}
                        {presses}
                    </div>
                </div>
            };
        };

        let Some(tree) = present else {
            return html! {
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::RAW_FORM_LINE)} data-test="raw-form-field" data-path={spelled.clone()}>
                    {label}
                    <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RAW_FORM_CONTROL)}>
                        <button
                            type="button"
                            class={classes!(class::RAW_FORM_ADD, class::RAW_FORM_FILL)}
                            data-test="raw-form-fill"
                            onclick={self.send(path, Edit::Set(default(self.schema, inner)))}
                        >
                            <icon name="plus" />
                            <span>{self.l10n.msg("raw-form-fill", &args([("field", spelled)]))}</span>
                        </button>
                        {presses}
                    </div>
                </div>
            };
        };

        html! {
            <div class={classes!(stack(Gap::Snug), class::RAW_FORM_GROUP)} data-test="raw-form-field" data-path={spelled}>
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RAW_FORM_LINE)}>
                    {label}
                    <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::RAW_FORM_CONTROL, class::RAW_FORM_END)}>
                        {clear}
                        {presses}
                    </div>
                </div>
                <div class={classes!(stack(Gap::Snug), class::RAW_FORM_BODY)}>
                    {self.body(inner, tree, path)}
                </div>
            </div>
        }
    }

    /// The choice of which variant a union is.
    fn variant(&self, union: &Union, current: Option<&Variant>, path: &[Step]) -> Html {
        let chosen = current.and_then(|current| {
            union
                .variants
                .iter()
                .position(|variant| variant.name == current.name)
        });

        let options = union
            .variants
            .iter()
            .enumerate()
            .map(|(at, variant)| {
                Choice::new(Some(at), variant.name.clone()).key(variant.name.clone())
            })
            .collect::<Vec<_>>();

        let picks = union
            .variants
            .iter()
            .map(|variant| Edit::Variant {
                tag: union.tag.clone(),
                name: variant.name.clone(),
                fill: members(self.schema, &variant.fields, 0),
            })
            .collect::<Vec<_>>();

        let path = path.to_vec();
        let onpatch = self.onpatch.clone();

        let onchange = Callback::from(move |at: Option<usize>| {
            if let Some(edit) = at.and_then(|at| picks.get(at)) {
                onpatch.emit(Patch {
                    path: path.clone(),
                    edit: edit.clone(),
                });
            }
        });

        html! {
            <Select<Option<usize>>
                current={chosen}
                {options}
                current_label={chosen.is_none().then(|| AttrValue::from(self.l10n.text("raw-unset")))}
                prompt={self.l10n.text("raw-variant-prompt")}
                test="raw-variant"
                {onchange}
            />
        }
    }
}

#[cfg(test)]
mod tests {
    use api::ValueExt;

    use super::*;

    fn json(text: &str) -> Tree {
        Tree::of(&api::value_from_json(text).unwrap()).unwrap()
    }

    fn text(tree: &Tree) -> String {
        tree.to_value().unwrap().to_json().unwrap()
    }

    fn link() -> (Schema, Type) {
        let schema = Schema::stored();
        let ty = schema.definition("graph-link").unwrap().clone();
        (schema, ty)
    }

    fn at(path: &[&str]) -> Vec<Step> {
        path.iter()
            .map(|step| match step.parse::<usize>() {
                Ok(at) => Step::Index(at),
                Err(_) => Step::Field(String::from(*step)),
            })
            .collect()
    }

    fn patch(tree: &mut Tree, path: &[&str], edit: Edit) {
        assert!(
            Patch {
                path: at(path),
                edit: edit.clone()
            }
            .apply(tree),
            "{path:?} {edit:?}"
        );
    }

    const LINK: &str = r#"{"version":2,"direction":"in","enabled":true,"exclusive":false,"rule":{"type":"eq","property":"node.name","value":"Kick"},"target":{"type":"port","channel":0}}"#;

    /// **A stored value reads into the form and back unchanged**, members in
    /// their order and numbers as they were written.
    #[test]
    fn a_value_round_trips_through_the_form() {
        let tree = json(LINK);
        assert_eq!(text(&tree), LINK);

        let (schema, ty) = link();
        assert!(fits(&schema, &ty, &tree));
        assert_eq!(normalize(&schema, &ty, &tree), tree);
    }

    /// **An object's member is set in place**, and one that may be left out
    /// is left out when cleared.
    #[test]
    fn an_objects_member_is_set_and_cleared() {
        let mut tree = json(r#"{"version":1,"rate":48000}"#);

        patch(&mut tree, &["rate"], Edit::Set(json("44100")));
        assert_eq!(text(&tree), r#"{"version":1,"rate":44100}"#);

        patch(&mut tree, &["quantum"], Edit::Set(json("256")));
        assert_eq!(text(&tree), r#"{"version":1,"rate":44100,"quantum":256}"#);

        patch(&mut tree, &["rate"], Edit::Clear);
        assert_eq!(text(&tree), r#"{"version":1,"quantum":256}"#);
    }

    /// **A list's entries are added, moved and removed**, each its own form.
    #[test]
    fn a_lists_entries_are_added_moved_and_removed() {
        let (schema, _) = link();
        let rule = Type::Ref(String::from("rule"));
        let mut tree = json(r#"{"type":"all","rules":[]}"#);

        let eq = Edit::Variant {
            tag: String::from("type"),
            name: String::from("eq"),
            fill: vec![],
        };

        patch(&mut tree, &["rules"], Edit::Push(default(&schema, &rule)));
        patch(&mut tree, &["rules"], Edit::Push(default(&schema, &rule)));
        patch(&mut tree, &["rules", "1"], eq);
        patch(
            &mut tree,
            &["rules", "1", "value"],
            Edit::Set(json(r#""Kick""#)),
        );
        assert_eq!(
            text(&tree),
            r#"{"type":"all","rules":[{"type":"all","rules":[]},{"type":"eq","rules":[],"value":"Kick"}]}"#
        );
        assert!(
            !fits(&schema, &rule, &tree),
            "eq has no property yet, and needs one"
        );

        patch(
            &mut tree,
            &["rules", "1", "property"],
            Edit::Set(json(r#""node.name""#)),
        );
        assert!(fits(&schema, &rule, &tree));

        patch(&mut tree, &["rules"], Edit::Swap(0));
        assert_eq!(
            text(&normalize(&schema, &rule, &tree)),
            r#"{"type":"all","rules":[{"type":"eq","value":"Kick","property":"node.name"},{"type":"all","rules":[]}]}"#
        );

        patch(&mut tree, &["rules"], Edit::Remove(0));
        assert_eq!(
            text(&tree),
            r#"{"type":"all","rules":[{"type":"all","rules":[]}]}"#
        );
    }

    /// **Switching a union's variant keeps the members the two share**, fills
    /// in what the new one needs, and drops the rest only once saved, so
    /// switching back first gives them back.
    #[test]
    fn a_variant_switch_keeps_what_it_shares_until_saved() {
        let (schema, ty) = link();
        let rule = Type::Ref(String::from("rule"));
        let Some(Type::Union(union)) = schema.resolve(&rule) else {
            panic!("a rule is a union");
        };

        let pick = |name: &str| Edit::Variant {
            tag: union.tag.clone(),
            name: String::from(name),
            fill: members(
                &schema,
                &union
                    .variants
                    .iter()
                    .find(|variant| variant.name == name)
                    .unwrap()
                    .fields,
                0,
            ),
        };

        let mut tree = json(LINK);
        patch(&mut tree, &["rule"], pick("match"));

        let rule_of = |tree: &Tree| text(tree.member("rule").unwrap());

        assert_eq!(
            rule_of(&tree),
            r#"{"type":"match","property":"node.name","value":"Kick","pattern":""}"#
        );
        assert!(fits(&schema, &ty, &tree), "a left-over member still fits");
        assert_eq!(
            rule_of(&normalize(&schema, &ty, &tree)),
            r#"{"type":"match","property":"node.name","pattern":""}"#
        );

        patch(&mut tree, &["rule"], pick("eq"));
        assert_eq!(
            rule_of(&normalize(&schema, &ty, &tree)),
            r#"{"type":"eq","property":"node.name","value":"Kick"}"#
        );
    }

    /// **What does not fit the form is told apart**: a member the type does
    /// not name, one that is missing, a tag naming no variant.
    #[test]
    fn a_value_off_its_type_does_not_fit() {
        let (schema, ty) = link();

        for (from, to) in [
            (r#""enabled":true"#, r#""enabled":true,"note":1"#),
            (r#""enabled":true,"#, ""),
            (r#""type":"eq""#, r#""type":"near""#),
            (r#""channel":0"#, r#""channel":"left""#),
        ] {
            let off = LINK.replacen(from, to, 1);
            assert_ne!(off, LINK);
            assert!(!fits(&schema, &ty, &json(&off)), "{off}");
        }
    }

    /// **A graph link filled in from nothing is one the desk reads**, so a
    /// form started from its defaults saves something that works.
    #[test]
    fn a_default_graph_link_is_read_back() {
        let (schema, ty) = link();
        let tree = default(&schema, &ty);

        assert!(fits(&schema, &ty, &tree), "{}", text(&tree));
        assert!(
            api::GraphLinkConfig::decode(&tree.to_value().unwrap()).is_some(),
            "{}",
            text(&tree)
        );
    }
}
