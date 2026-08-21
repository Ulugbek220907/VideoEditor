window.LibraryView = {
    async init() {
        if (!Auth.currentUser) {
            document.getElementById('main-content').innerHTML = '<p>Please log in.</p>';
            return;
        }
        
        try {
            const [liked, recent, playlists] = await Promise.all([
                API.get('/library/likes'),
                API.get('/library/recent'),
                API.get('/library/playlists')
            ]);
            
            this.renderGrid('liked-grid', liked);
            this.renderGrid('recent-grid', recent);
            
            const pGrid = document.getElementById('playlists-grid');
            pGrid.innerHTML = playlists.map(p => `
                <div class="card" onclick="Router.navigate('/playlist?id=${p.id}')">
                    <img src="${p.cover_url || '/placeholder.png'}" alt="Cover">
                    <div class="card-title">${p.name}</div>
                </div>
            `).join('');
            
        } catch (e) {
            console.error(e);
        }
    },
    
    renderGrid(elementId, tracks) {
        const grid = document.getElementById(elementId);
        if (!tracks.length) {
            grid.innerHTML = '<p>No tracks here yet.</p>';
            return;
        }
        grid.innerHTML = tracks.map(track => `
            <div class="card" onclick='Player.playTrack(${JSON.stringify(track).replace(/'/g, "&apos;")})'>
                <img src="${track.cover_url || '/placeholder.png'}" alt="Cover">
                <div class="card-title">${track.title}</div>
                <div class="card-subtitle">${track.artist_name}</div>
            </div>
        `).join('');
    },
    
    async createPlaylist() {
        const name = prompt("Enter playlist name:");
        if (name) {
            try {
                await API.post('/playlists', { name });
                this.init();
            } catch (e) {
                alert(e.message);
            }
        }
    }
};
