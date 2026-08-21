from fastapi import APIRouter, Depends, HTTPException
from sqlalchemy.orm import Session
from typing import List
from app.db.database import get_db
from app.models.playlist import Playlist, PlaylistTrack
from app.models.track import Track
from app.models.user import User
from app.schemas.playlist import PlaylistCreate, Playlist as PlaylistSchema, PlaylistUpdate, PlaylistTrackAdd, PlaylistTrack as PlaylistTrackSchema
from app.routers.deps import get_current_user

router = APIRouter()

@router.post("/", response_model=PlaylistSchema)
def create_playlist(playlist_in: PlaylistCreate, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    db_playlist = Playlist(
        **playlist_in.dict(),
        owner_id=current_user.id
    )
    db.add(db_playlist)
    db.commit()
    db.refresh(db_playlist)
    return db_playlist

@router.get("/{playlist_id}", response_model=PlaylistSchema)
def get_playlist(playlist_id: int, db: Session = Depends(get_db)):
    playlist = db.query(Playlist).filter(Playlist.id == playlist_id).first()
    if not playlist:
        raise HTTPException(status_code=404, detail="Playlist not found")
    return playlist

@router.get("/{playlist_id}/tracks", response_model=List[PlaylistTrackSchema])
def get_playlist_tracks(playlist_id: int, db: Session = Depends(get_db)):
    playlist = db.query(Playlist).filter(Playlist.id == playlist_id).first()
    if not playlist:
        raise HTTPException(status_code=404, detail="Playlist not found")
    
    tracks = db.query(PlaylistTrack).filter(PlaylistTrack.playlist_id == playlist_id).order_by(PlaylistTrack.position).all()
    return tracks

@router.post("/{playlist_id}/tracks")
def add_track_to_playlist(playlist_id: int, track_in: PlaylistTrackAdd, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    playlist = db.query(Playlist).filter(Playlist.id == playlist_id).first()
    if not playlist:
        raise HTTPException(status_code=404, detail="Playlist not found")
    if playlist.owner_id != current_user.id:
        raise HTTPException(status_code=403, detail="Not authorized")
        
    track = db.query(Track).filter(Track.id == track_in.track_id).first()
    if not track:
        raise HTTPException(status_code=404, detail="Track not found")
        
    # Check if already in playlist
    existing = db.query(PlaylistTrack).filter(PlaylistTrack.playlist_id == playlist_id, PlaylistTrack.track_id == track_in.track_id).first()
    if existing:
        return {"message": "Track already in playlist"}
        
    # Get max position
    max_pos = db.query(PlaylistTrack).filter(PlaylistTrack.playlist_id == playlist_id).order_by(PlaylistTrack.position.desc()).first()
    next_pos = max_pos.position + 1 if max_pos else 0
    
    new_pt = PlaylistTrack(
        playlist_id=playlist_id,
        track_id=track_in.track_id,
        position=next_pos
    )
    db.add(new_pt)
    db.commit()
    return {"message": "Track added to playlist"}

@router.delete("/{playlist_id}/tracks/{track_id}")
def remove_track_from_playlist(playlist_id: int, track_id: int, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    playlist = db.query(Playlist).filter(Playlist.id == playlist_id).first()
    if not playlist:
        raise HTTPException(status_code=404, detail="Playlist not found")
    if playlist.owner_id != current_user.id:
        raise HTTPException(status_code=403, detail="Not authorized")
        
    pt = db.query(PlaylistTrack).filter(PlaylistTrack.playlist_id == playlist_id, PlaylistTrack.track_id == track_id).first()
    if not pt:
        raise HTTPException(status_code=404, detail="Track not in playlist")
        
    db.delete(pt)
    db.commit()
    return {"message": "Track removed from playlist"}

@router.put("/{playlist_id}/tracks/reorder")
def reorder_tracks(playlist_id: int, track_ids: List[int], db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    playlist = db.query(Playlist).filter(Playlist.id == playlist_id).first()
    if not playlist:
        raise HTTPException(status_code=404, detail="Playlist not found")
    if playlist.owner_id != current_user.id:
        raise HTTPException(status_code=403, detail="Not authorized")
        
    for index, track_id in enumerate(track_ids):
        pt = db.query(PlaylistTrack).filter(PlaylistTrack.playlist_id == playlist_id, PlaylistTrack.track_id == track_id).first()
        if pt:
            pt.position = index
            
    db.commit()
    return {"message": "Tracks reordered"}
