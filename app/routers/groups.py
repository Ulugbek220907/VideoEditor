from fastapi import APIRouter, Depends, HTTPException
from sqlalchemy.orm import Session
from typing import List
from app.db.database import get_db
from app.models.group import Group, GroupMember, GroupPlaylistTrack
from app.models.user import User
from app.models.track import Track
from app.schemas.group import GroupCreate, Group as GroupSchema, GroupMember as GroupMemberSchema, GroupPlaylistTrackAdd
from app.routers.deps import get_current_user

router = APIRouter()

@router.post("/", response_model=GroupSchema)
def create_group(group_in: GroupCreate, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    db_group = Group(
        **group_in.dict(),
        owner_id=current_user.id
    )
    db.add(db_group)
    db.commit()
    db.refresh(db_group)
    
    # Add owner as admin member
    member = GroupMember(group_id=db_group.id, user_id=current_user.id, role="admin")
    db.add(member)
    db.commit()
    
    return db_group

@router.get("/{group_id}", response_model=GroupSchema)
def get_group(group_id: int, db: Session = Depends(get_db)):
    group = db.query(Group).filter(Group.id == group_id).first()
    if not group:
        raise HTTPException(status_code=404, detail="Group not found")
    return group

@router.post("/{group_id}/join")
def join_group(group_id: int, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    group = db.query(Group).filter(Group.id == group_id).first()
    if not group:
        raise HTTPException(status_code=404, detail="Group not found")
        
    member_count = db.query(GroupMember).filter(GroupMember.group_id == group_id).count()
    if member_count >= 30:
        raise HTTPException(status_code=400, detail="Group is full (max 30 members)")
        
    existing = db.query(GroupMember).filter(GroupMember.group_id == group_id, GroupMember.user_id == current_user.id).first()
    if existing:
        raise HTTPException(status_code=400, detail="Already a member")
        
    new_member = GroupMember(group_id=group_id, user_id=current_user.id, role="member")
    db.add(new_member)
    db.commit()
    return {"message": "Joined group"}

@router.get("/{group_id}/members")
def get_group_members(group_id: int, db: Session = Depends(get_db)):
    members = db.query(GroupMember).filter(GroupMember.group_id == group_id).all()
    return members

@router.get("/{group_id}/tracks")
def get_group_tracks(group_id: int, db: Session = Depends(get_db)):
    tracks = db.query(GroupPlaylistTrack).filter(GroupPlaylistTrack.group_id == group_id).order_by(GroupPlaylistTrack.position).all()
    return tracks

@router.post("/{group_id}/tracks")
def add_group_track(group_id: int, track_in: GroupPlaylistTrackAdd, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    # Verify membership
    member = db.query(GroupMember).filter(GroupMember.group_id == group_id, GroupMember.user_id == current_user.id).first()
    if not member:
        raise HTTPException(status_code=403, detail="Not a member of this group")
        
    track = db.query(Track).filter(Track.id == track_in.track_id).first()
    if not track:
        raise HTTPException(status_code=404, detail="Track not found")
        
    # Get max position
    max_pos = db.query(GroupPlaylistTrack).filter(GroupPlaylistTrack.group_id == group_id).order_by(GroupPlaylistTrack.position.desc()).first()
    next_pos = max_pos.position + 1 if max_pos else 0
    
    new_pt = GroupPlaylistTrack(
        group_id=group_id,
        track_id=track_in.track_id,
        added_by=current_user.id,
        position=next_pos
    )
    db.add(new_pt)
    db.commit()
    return {"message": "Track added to group playlist"}
