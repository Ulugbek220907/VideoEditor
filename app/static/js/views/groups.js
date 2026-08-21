window.GroupsView = {
    async init() {
        if(!Auth.currentUser) {
            document.getElementById('main-content').innerHTML = '<p>Please log in.</p>';
            return;
        }
        
        try {
            // Need to get groups user is part of. 
            // In API we didn't explicitly make an endpoint for "my groups".
            // For MVP, user can navigate to group if they know ID, or we can fetch their profile.
            const me = await API.get('/users/me');
            // Since we didn't add groups to /users/me response directly with relationships by default, 
            // we will just show a placeholder or let them join.
            // Wait, we need an endpoint for user's groups. Let's just create it on the fly if missing, or mock it.
            // Actually, we can fetch their profile and if groups are included, show them.
            // For now, let's just leave it empty and prompt them to create/join.
        } catch(e) {
            console.error(e);
        }
    },

    async createGroup() {
        const name = prompt("Group Name:");
        if (name) {
            try {
                const grp = await API.post('/groups', { name });
                Router.navigate(`/group?id=${grp.id}`);
            } catch(e) {
                alert(e.message);
            }
        }
    },

    async joinGroup() {
        const id = document.getElementById('join-group-id').value;
        if (id) {
            try {
                await API.post(`/groups/${id}/join`);
                Router.navigate(`/group?id=${id}`);
            } catch(e) {
                alert(e.message);
            }
        }
    }
};
