from fastapi import APIRouter, Depends, HTTPException
from sqlalchemy.orm import Session
from typing import List
from app.db.database import get_db
from app.models.user import User, Follow
from app.schemas.user import User as UserSchema, UserUpdate
from app.routers.deps import get_current_user

router = APIRouter()

@router.get("/me", response_model=UserSchema)
def read_users_me(current_user: User = Depends(get_current_user)):
    return current_user

@router.put("/me", response_model=UserSchema)
def update_user_me(user_in: UserUpdate, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    if user_in.avatar_url is not None:
        current_user.avatar_url = user_in.avatar_url
    if user_in.bio is not None:
        current_user.bio = user_in.bio
    if user_in.is_public is not None:
        current_user.is_public = user_in.is_public
    db.commit()
    db.refresh(current_user)
    return current_user

@router.get("/{username}", response_model=UserSchema)
def get_user(username: str, db: Session = Depends(get_db)):
    user = db.query(User).filter(User.username == username).first()
    if not user:
        raise HTTPException(status_code=404, detail="User not found")
    return user

@router.post("/{username}/follow")
def follow_user(username: str, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    user_to_follow = db.query(User).filter(User.username == username).first()
    if not user_to_follow:
        raise HTTPException(status_code=404, detail="User not found")
    if user_to_follow.id == current_user.id:
        raise HTTPException(status_code=400, detail="Cannot follow yourself")
        
    follow = db.query(Follow).filter(Follow.follower_id == current_user.id, Follow.followed_id == user_to_follow.id).first()
    if follow:
        raise HTTPException(status_code=400, detail="Already following this user")
        
    new_follow = Follow(follower_id=current_user.id, followed_id=user_to_follow.id)
    db.add(new_follow)
    db.commit()
    return {"message": f"Successfully followed {username}"}

@router.delete("/{username}/follow")
def unfollow_user(username: str, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    user_to_unfollow = db.query(User).filter(User.username == username).first()
    if not user_to_unfollow:
        raise HTTPException(status_code=404, detail="User not found")
        
    follow = db.query(Follow).filter(Follow.follower_id == current_user.id, Follow.followed_id == user_to_unfollow.id).first()
    if not follow:
        raise HTTPException(status_code=400, detail="Not following this user")
        
    db.delete(follow)
    db.commit()
    return {"message": f"Successfully unfollowed {username}"}
