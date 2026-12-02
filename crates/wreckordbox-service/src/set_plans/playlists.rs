use serde::Deserialize;
use serde_json::{json,Value};
use rbl_index::TrackSource;
use rbl_library::{history::LibraryEdit,plan_playlist,Touched};
use wreckordbox_setplan::{Recipe,sequence};
use wreckordbox_sidecar::set_plans::NewSetPlan;
use super::{changes,candidates,codes,commands,events,facts,inspect,pool,read_recipe,resolve_sections,service_codes,stems,Build,OpenLibrary,Request,ServiceError,Stems,Store};

fn bad(message:impl Into<String>)->ServiceError {ServiceError::new(service_codes::BAD_REQUEST,message)}

pub(crate) fn origin(stems:&Stems,id:&str)->Result<Option<Value>,ServiceError>{
    inspect(stems,|store|match store {
        Store::Open(s)=>s.playlist_origin(id),
        Store::Snapshot(s)=>s.playlist_origin(id),
        Store::Absent=>Ok(None),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromPlaylist {
    playlist:String,
    name:Option<String>,
    recipe:Option<String>,
    recipe_file:Option<String>,
    source:facts::SourceArg,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadPlaylist {playlist:String}

fn playlist(library:&OpenLibrary,given:&str)->Result<(String,String,Vec<String>),ServiceError>{
    let index=library.index()?;
    let source=crate::tracks::playlist_source(&index,given)?;
    let (TrackSource::Playlist(at)|TrackSource::SmartPlaylist(at))=source else {return Err(bad("choose a playlist with tracks"));};
    let tree=index.playlists();
    let id=tree.ids.get(at).ok_or_else(||bad("playlist is unavailable"))?.to_string();
    let rows=index.source_rows_unlocked(&tree,&source);
    let ids=rows.iter().filter_map(|&i|index.ids.get(i as usize).map(ToString::to_string)).collect();
    Ok((id,tree.name(at).to_owned(),ids))
}

pub(crate) fn view(library:&OpenLibrary,stems:&Stems,request:&Request)->Result<Value,ServiceError>{
    let keep=request.command==commands::SETPLANS_FROM_PLAYLIST;
    let args:FromPlaylist=if keep {facts::arguments(request)?}else{
        let read:ReadPlaylist=facts::arguments(request)?;
        FromPlaylist{playlist:read.playlist,name:None,recipe:None,recipe_file:None,source:facts::SourceArg{kind:facts::SourceKind::Tool,name:"set-view".into()}}
    };
    let (id,playlist_name,ids)=playlist(library,&args.playlist)?;
    let from=origin(stems,&id)?;
    let recipe_text=if keep {args.recipe.as_deref()}else{from.as_ref().and_then(|v|v["recipe"].as_str())};
    let mut recipe=match recipe_text.filter(|s|!s.is_empty()){
        None=>Recipe::draft(ids.len()),
        Some(text)=>read_recipe(stems,text,!keep).map_err(|p|ServiceError::new(codes::RECIPE_INVALID,p.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?,
    };
    let wanted=Build{recipe:recipe_text.unwrap_or_default().into(),recipe_file:args.recipe_file,ids:ids.clone(),selection:None,source:args.source};
    resolve_sections(&mut recipe,&wanted,&|query|pool(library,query))?;
    let (found,_,_)=candidates(stems,&recipe,&pool(library,&wanted)?)?;
    let by_id:std::collections::BTreeMap<_,_>=found.iter().map(|c|(&c.id,c)).collect();
    let ordered=ids.iter().map(|id|by_id.get(id).map(|c|(*c).clone()).ok_or_else(||bad(format!("track {id} disappeared")))).collect::<Result<Vec<_>,_>>()?;
    let as_of=recipe.recency.as_ref().and_then(|r|r.as_of.clone().or_else(||ordered.iter().filter_map(|c|c.added.clone()).max()));
    let scored=sequence::rescore(&recipe,&ordered,as_of);
    if !keep {return Ok(json!({"playlist":id,"name":playlist_name,"origin":from,"recipe":recipe_text,"criteria":recipe,"plan":scored}));}
    let source=facts::source(&wanted.source)?;
    let name=args.name.unwrap_or(playlist_name);
    if name.trim().is_empty(){return Err(bad("give the Set plan a name"));}
    let kept=stems.sidecar()?.record_set_plan(&NewSetPlan {
        source:&source,description:&format!("Start Set plan {name:?} from playlist {id}"),name:&name,recipe:&wanted.recipe,recipe_file:wanted.recipe_file.as_deref(),pool:&ids,plan:&json!(scored).to_string(),
        outcome:&format!("Draft of {} tracks in playlist order",ids.len())
    }).map_err(|e|stems::sidecar_error(&e))?;
    stems.publish(events::SET_PLAN_BUILT,json!({"id":kept.id,"run":kept.run,"name":name,"tracks":ids.len(),"score":scored.score}));
    Ok(json!(kept))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToPlaylist {
    id:i64,
    name:Option<String>,
    folder:Option<String>,
    replace:Option<String>,
    #[serde(default)] dry_run:bool,
}

fn difference(a:&[String],b:&[String])->Vec<String>{
    let mut counts=std::collections::BTreeMap::new();
    for id in b {*counts.entry(id).or_insert(0usize)+=1;}
    a.iter().filter(|id| {
        let count=counts.entry(*id).or_default();
        if *count==0 {true} else {*count-=1;false}
    }).cloned().collect()
}

pub(crate) fn save(library:&OpenLibrary,stems:&Stems,request:&Request)->Result<(Value,Option<crate::protocol::LibraryChanged>),ServiceError>{
    let args:ToPlaylist=facts::arguments(request)?;
    if args.replace.is_some() && (args.folder.is_some() || args.name.is_some()) {return Err(bad("--replace keeps the existing playlist name and folder"));}
    let kept=changes::find(stems,args.id)?;
    let tracks:Vec<String>=kept.plan["tracks"].as_array().ok_or_else(||bad("no draft order"))?.iter().map(|t|t["id"].as_str().map(str::to_owned).ok_or_else(||bad("draft track has no id"))).collect::<Result<_,_>>()?;
    let replacing=args.replace.as_deref().map(|p|playlist(library,p)).transpose()?;
    let (replace,name,previous)=match replacing {Some((id,name,old))=>(Some(id),name,old),None=>(None,args.name.unwrap_or_else(||kept.name.clone()),Vec::new())};
    if name.trim().is_empty(){return Err(bad("give the playlist a name"));}
    let parent=if let Some(folder)=args.folder.as_deref().filter(|f|*f!="root"){
        let index=library.index()?;
        let TrackSource::PlaylistFolder(at)=crate::tracks::playlist_source(&index,folder)? else{return Err(bad("choose a playlist folder"));};
        let tree=index.playlists();
        tree.ids.get(at).ok_or_else(||bad("folder unavailable"))?.to_string()
    }else{"root".into()};
    let mut result=json!({"id":args.id,"playlist":replace,"name":name,"tracks":tracks.len(),"dry_run":args.dry_run,
        "leaves":difference(&previous,&tracks),"joins":difference(&tracks,&previous)});
    if args.dry_run {return Ok((result,None));}
    let previous_origin=replace.as_deref().map(|p|origin(stems,p)).transpose()?.flatten().unwrap_or(Value::Null);
    let origin=json!({"id":kept.id,"name":kept.name,"recipe":kept.recipe,"run":kept.run});
    let (id,changed)=library.recorded_edit(Touched::Playlists,"Save Set plan as playlist",move |writer|{
        let edit=plan_playlist::save(writer,plan_playlist::Save{replace:replace.as_deref(),name:&name,parent:&parent,tracks:&tracks,previous_origin,origin})?;
        Ok((edit.playlist.clone(),LibraryEdit::PlanPlaylist(edit)))
    })?;
    result["playlist"]=json!(id);
    Ok((result,Some(changed)))
}
